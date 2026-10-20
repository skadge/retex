//! Page checkpoints (`--watch`): after an edit, the build resumes from the
//! last page before it instead of from `\begin{document}`.
//!
//! Once `\begin{document}` is done, and after each page is shipped out
//! ([`Engine::page_hook`]), the pass forks: the child is a checkpoint and
//! waits, the parent goes on. The process holding the preamble snapshot
//! (see [`crate::snapshot`]) listens on a Unix socket; each checkpoint
//! connects to it, gives its page and waits for a command. To resume, the holder looks for the last checkpoint
//! still usable: each checkpoint it asks checks that what it read and
//! wrote is unchanged on disk (as the preamble snapshot does). The one
//! chosen forks the resumed pass, which sends its result through a
//! connection of its own. A checkpoint whose connection closes exits.
//!
//! The socket is in Linux's abstract namespace, so that nothing is left in
//! the file system; elsewhere there are no page checkpoints. See
//! `docs/design/incremental-rebuilds.md`.

#![allow(unsafe_code)] // audited: see ARCHITECTURE.md

use std::io::{Read, Write};
use std::os::unix::net::{SocketAddr, UnixListener, UnixStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use retex_engine::Engine;

use crate::snapshot;

/// The holder's address, set before the first pass forks.
static ADDR: OnceLock<SocketAddr> = OnceLock::new();

/// The pass this process belongs to, as numbered by the holder: a
/// checkpoint of an earlier pass that connects late is ignored.
static PASS: AtomicU64 = AtomicU64::new(0);

/// When this pass took its last checkpoint.
static LAST: Mutex<Option<Instant>> = Mutex::new(None);

/// A checkpoint connecting (followed by the pass and the page).
const CHECKPOINT: u8 = b'c';
/// A resumed pass connecting (followed by the pass and the page), to send
/// its result.
const RESULT: u8 = b'p';
/// To a checkpoint: whether it is usable (followed by 8 unused bytes).
const QUERY: u8 = b'q';
/// To a checkpoint: resume (followed by the new pass's number).
const RESUME: u8 = b'r';
/// From a checkpoint: usable, or resumed.
const YES: u8 = b'y';
/// From a checkpoint: not usable.
const NO: u8 = b'n';

fn debug() -> bool {
    std::env::var_os("RETEX_DEBUG_PASSES").is_some()
}

/// The least typesetting time between two checkpoints of a pass
/// (`RETEX_CHECKPOINT_MS`, 150 ms by default). Each checkpoint costs the
/// pass about 10 to 30 ms, in the fork and in the memory pages copied
/// afterwards (measured on the 30-page proposal: 0.33 s more for a pass
/// at 50 ms, 0.22 s at 150 ms, 0.19 s at 300 ms).
fn spacing() -> Duration {
    static SPACING: OnceLock<Duration> = OnceLock::new();
    *SPACING.get_or_init(|| {
        let ms = std::env::var("RETEX_CHECKPOINT_MS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(150);
        Duration::from_millis(ms)
    })
}

#[cfg(target_os = "linux")]
fn bind() -> Option<(UnixListener, SocketAddr)> {
    use std::os::linux::net::SocketAddrExt;
    let name = format!(
        "retex-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    );
    let addr = SocketAddr::from_abstract_name(name).ok()?;
    let listener = UnixListener::bind_addr(&addr).ok()?;
    Some((listener, addr))
}

#[cfg(not(target_os = "linux"))]
fn bind() -> Option<(UnixListener, SocketAddr)> {
    None
}

/// Connects to the holder, introducing this process as `kind`.
fn connect(kind: u8, page: u32) -> Option<UnixStream> {
    let mut s = UnixStream::connect_addr(ADDR.get()?).ok()?;
    let mut head = vec![kind];
    head.extend_from_slice(&PASS.load(Ordering::Relaxed).to_le_bytes());
    head.extend_from_slice(&page.to_le_bytes());
    s.write_all(&head).ok()?;
    Some(s)
}

/// Reads what [`connect`] sent: kind, pass, page.
fn introduction(s: &mut UnixStream) -> Option<(u8, u64, u32)> {
    let mut head = [0; 13];
    s.read_exact(&mut head).ok()?;
    Some((
        head[0],
        u64::from_le_bytes(head[1..9].try_into().ok()?),
        u32::from_le_bytes(head[9..].try_into().ok()?),
    ))
}

/// A checkpoint, as the holder knows it.
struct Checkpoint {
    /// The pages shipped out before it (0 for the one where the document
    /// begins).
    page: u32,
    stream: UnixStream,
}

/// The holder's side: the checkpoints of the last pass.
pub struct Holder {
    listener: UnixListener,
    /// By page.
    checkpoints: Vec<Checkpoint>,
    /// The number of the current pass.
    pass: u64,
}

impl Holder {
    /// Starts listening, and makes `engine` take checkpoints. `None` if
    /// page checkpoints are not available.
    pub fn new(engine: &mut Engine) -> Option<Holder> {
        let (listener, addr) = bind()?;
        ADDR.set(addr).ok()?;
        engine.page_hook = Some(checkpoint);
        Some(Holder {
            listener,
            checkpoints: Vec::new(),
            pass: 0,
        })
    }

    /// Before a pass starts from the preamble snapshot: drops all
    /// checkpoints (their files may have changed), and numbers the pass
    /// (inherited by the forked process).
    pub fn start_pass(&mut self) {
        self.checkpoints.clear();
        self.pass += 1;
        PASS.store(self.pass, Ordering::Relaxed);
        *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    }

    /// Takes in the checkpoints that connected.
    pub fn collect(&mut self) {
        if self.listener.set_nonblocking(true).is_err() {
            return;
        }
        while let Ok((s, _)) = self.listener.accept() {
            self.add(s);
        }
    }

    /// Takes in a new connection if it is a checkpoint of the current
    /// pass; otherwise returns it with its kind and page.
    fn add(&mut self, mut s: UnixStream) -> Option<(u8, u32, UnixStream)> {
        let _ = s.set_nonblocking(false);
        let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
        let (kind, pass, page) = introduction(&mut s)?;
        let _ = s.set_read_timeout(None);
        if pass != self.pass {
            return None;
        }
        if kind == CHECKPOINT {
            // Pages only increase within a pass.
            self.checkpoints.push(Checkpoint { page, stream: s });
            return None;
        }
        Some((kind, page, s))
    }

    /// Resumes the build from the newest checkpoint still usable; returns
    /// the connection the resumed pass sends its result through, or `None`
    /// if no checkpoint is usable.
    pub fn resume(&mut self) -> Option<UnixStream> {
        self.pass += 1;
        // A checkpoint is usable if everything read and written before it
        // is unchanged, so all checkpoints before a usable one are usable
        // too: the search is a bisection. The checkpoints after the one
        // used are dropped (they exit).
        let (mut usable, mut unusable) = (0, self.checkpoints.len());
        while usable < unusable {
            let mid = usable + (unusable - usable) / 2;
            if ask(&mut self.checkpoints[mid].stream, QUERY, 0) {
                usable = mid + 1;
            } else {
                unusable = mid;
            }
        }
        self.checkpoints.truncate(usable);
        let c = self.checkpoints.last_mut()?;
        let page = c.page;
        if !ask(&mut c.stream, RESUME, self.pass) {
            self.checkpoints.pop();
            return None;
        }
        // The resumed pass connects at once; if it cannot, it exits, and
        // the build starts from the preamble snapshot.
        if self.listener.set_nonblocking(true).is_err() {
            return None;
        }
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(10) {
            match self.listener.accept() {
                Ok((s, _)) => {
                    if let Some((RESULT, p, s)) = self.add(s)
                        && p == page
                    {
                        return Some(s);
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(1));
                }
                Err(_) => return None,
            }
        }
        None
    }
}

/// Sends a command to a checkpoint; returns whether it answered yes.
fn ask(s: &mut UnixStream, cmd: u8, arg: u64) -> bool {
    let mut msg = vec![cmd];
    msg.extend_from_slice(&arg.to_le_bytes());
    let mut reply = [0];
    s.write_all(&msg).is_ok() && s.read_exact(&mut reply).is_ok() && reply[0] == YES
}

/// The page hook: takes a checkpoint if the last one is old enough.
fn checkpoint(engine: &mut Engine) {
    {
        let last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if last.is_some_and(|t| t.elapsed() < spacing()) {
            return;
        }
    }
    // The spinner's thread stops while the process forks.
    crate::progress::suspend();
    // Flushes the output files and waits for the PDF streams being
    // compressed.
    let outputs = engine.snapshot_outputs();
    if snapshot::fork_safe() {
        snapshot::flush_all();
        // SAFETY: a plain system call; the child continues with a copy of
        // this process's only working thread (see `snapshot::fork_safe`).
        let pid = unsafe { libc::fork() };
        if pid == 0 {
            wait(engine, &outputs);
            return;
        }
        if pid > 0 {
            *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
        }
    }
    crate::progress::resume();
}

/// In the checkpoint: waits for commands from the holder. Returns only in
/// a pass resumed from it.
fn wait(engine: &mut Engine, outputs: &[retex_engine::snapshot::OpenOutput]) {
    // The pass goes on and sends its result; this process does not.
    snapshot::close_result_pipe();
    let page = engine.total_pages;
    let Some(mut s) = connect(CHECKPOINT, page) else {
        std::process::exit(0)
    };
    let inputs = snapshot::Inputs::of(engine);
    loop {
        let mut cmd = [0; 9];
        if s.read_exact(&mut cmd).is_err() || ![QUERY, RESUME].contains(&cmd[0]) {
            // The holder dropped this checkpoint, or is gone.
            std::process::exit(0);
        }
        reap();
        let usable = match inputs.changed() {
            Some(p) => Err(p.clone()),
            None => engine.reloaded_inputs(),
        };
        let reload = match usable {
            Ok(r) => r,
            Err(p) => {
                if debug() {
                    eprintln!(
                        "[passes] checkpoint {} not usable: {} changed",
                        place(page),
                        p.display()
                    );
                }
                let _ = s.write_all(&[NO]);
                continue;
            }
        };
        if cmd[0] == QUERY {
            let _ = s.write_all(&[YES]);
            continue;
        }
        snapshot::flush_all();
        // SAFETY: as in `checkpoint`; this process has a single thread.
        let pid = unsafe { libc::fork() };
        if pid == 0 {
            drop(s);
            PASS.store(
                u64::from_le_bytes(cmd[1..].try_into().unwrap_or_default()),
                Ordering::Relaxed,
            );
            *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
            let Some(result) = connect(RESULT, page) else {
                std::process::exit(1)
            };
            snapshot::set_result_pipe(result.into());
            if debug() {
                eprintln!("[passes] pass 1 resumes {}", place(page));
            }
            if let Err(e) = engine.resume_outputs(outputs) {
                eprintln!("retex: cannot reopen output files: {e}");
                std::process::exit(1);
            }
            engine.reload_inputs(reload);
            crate::progress::enable();
            crate::progress::start_pass(1, "");
            crate::progress::set_pages(page);
            return;
        }
        let _ = s.write_all(&[if pid > 0 { YES } else { NO }]);
    }
}

/// Where a checkpoint is, for debugging output.
fn place(page: u32) -> String {
    match page {
        0 => "where the document begins".to_owned(),
        n => format!("after page {n}"),
    }
}

/// Collects the passes forked from this checkpoint that ended.
fn reap() {
    // SAFETY: plain system calls on this process's children.
    while unsafe { libc::waitpid(-1, std::ptr::null_mut(), libc::WNOHANG) } > 0 {}
}
