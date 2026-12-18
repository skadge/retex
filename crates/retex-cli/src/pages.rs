//! Page checkpoints (`--watch`): after an edit, the build resumes from the
//! last page before it instead of from `\begin{document}`.
//!
//! Once `\begin{document}` is done, and after each page is shipped out
//! ([`Engine::page_hook`]), the pass forks: the child is a checkpoint and
//! waits, the parent goes on. The process holding the preamble snapshot
//! (see [`crate::snapshot`]) listens on a Unix socket; each checkpoint
//! connects to it, gives its page and waits for a command. To resume, the
//! holder looks for the last checkpoint still usable: each checkpoint it
//! asks checks that what it read and wrote is unchanged on disk (as the
//! preamble snapshot does). The one chosen forks the resumed pass, which
//! sends its result through a connection of its own. A checkpoint whose
//! connection closes exits.
//!
//! The checkpoints after the one used stay, as the previous build's state
//! at their pages: at those pages, the resumed pass compares the
//! fingerprint of its state with theirs ([`Engine::fingerprint`]). From a
//! page where they agree on, the previous build's output is what the
//! resumed pass would write.
//!
//! A pass keeps at most [`cap`] checkpoints: past it, it drops every
//! other one and takes them twice as far apart, so that they cover the
//! whole document more coarsely instead of growing in number with its
//! length (#106). The holder thins those it keeps between builds the
//! same way, and lets the previous build's go once the resumed pass is
//! past their pages.
//!
//! The socket is in Linux's abstract namespace, so that nothing is left in
//! the file system; elsewhere there are no page checkpoints. See
//! `docs/design/incremental-rebuilds.md`.

#![allow(unsafe_code)] // audited: see ARCHITECTURE.md

use std::io::{Read, Write};
use std::os::unix::net::{SocketAddr, UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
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

/// This pass's checkpoints (its child processes), by page.
static KIDS: Mutex<Vec<libc::pid_t>> = Mutex::new(Vec::new());

/// How many times this pass doubled the spacing of its checkpoints.
static DOUBLED: AtomicU32 = AtomicU32::new(0);

/// A checkpoint connecting (followed by the pass and the page).
const CHECKPOINT: u8 = b'c';
/// A resumed pass connecting (followed by the pass and the page), to send
/// its result.
const RESULT: u8 = b'p';
/// To a checkpoint: whether it is usable (followed by 8 unused bytes).
const QUERY: u8 = b'q';
/// To a checkpoint: resume (followed by the new pass's number).
const RESUME: u8 = b'r';
/// To a checkpoint before the one a build resumes from: read the files
/// being read again (followed by 8 unused bytes), so that what follows
/// its point is the text the build uses, as the output after its page
/// will be.
const RELOAD: u8 = b'l';
/// From a checkpoint: usable, or resumed.
const YES: u8 = b'y';
/// From a checkpoint: not usable.
const NO: u8 = b'n';
/// To a checkpoint: the fingerprint of its state (followed by 8 unused
/// bytes); it answers with the fingerprint and its parts.
const FINGERPRINT: u8 = b'f';
/// From a resumed pass to the holder: the fingerprint of its state at a
/// page where the previous build has a checkpoint (followed by the page,
/// the fingerprint and its parts); the holder answers yes or no.
const CONVERGE: u8 = b'Q';
/// From a resumed pass to the holder: its result follows.
pub const DONE: u8 = b'R';
/// A final checkpoint connecting (followed by the pass and the page): the
/// run before it finishes its output file.
const FINAL: u8 = b'e';
/// To a final checkpoint: keep the output file's content now (followed by
/// 8 unused bytes), before a resumed pass changes it.
const SAVE: u8 = b's';
/// To a final checkpoint: write the output spliced from another run's
/// (followed by the length of the data: where its own output is cut, the
/// other run's file, the other run's prefix), then exit.
const SPLICE: u8 = b'x';
/// From a resumed pass, after the holder found its state the same as the
/// previous build's: where its output file went, its first name, and what
/// it wrote so far (`retex_pdf::Prefix`).
const PREFIX: u8 = b'P';

/// In a resumed pass: the pages after which the previous build has
/// checkpoints.
static TARGETS: Mutex<Vec<u32>> = Mutex::new(Vec::new());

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

/// The most checkpoints a pass keeps, and the holder between builds
/// (`RETEX_CHECKPOINTS`, 32 by default; 0 turns page checkpoints off).
/// Each holds the memory its pass changed after it forked: some
/// megabytes, more with large pictures.
fn cap() -> usize {
    static CAP: OnceLock<usize> = OnceLock::new();
    *CAP.get_or_init(|| {
        std::env::var("RETEX_CHECKPOINTS")
            .ok()
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(32)
    })
}

/// Drops every other item of `v` (the first and the last stay) until it
/// has at most `cap` (at least 2); returns those dropped.
fn thin<T>(v: &mut Vec<T>, cap: usize) -> Vec<T> {
    let cap = cap.max(2);
    let mut dropped = Vec::new();
    while v.len() > cap {
        let last = v.len() - 1;
        let mut kept = Vec::with_capacity(v.len() / 2 + 1);
        for (i, x) in v.drain(..).enumerate() {
            if i % 2 == 0 || i == last {
                kept.push(x);
            } else {
                dropped.push(x);
            }
        }
        *v = kept;
    }
    dropped
}

/// Whether the process at the other end of `s` is still there.
fn alive(s: &UnixStream) -> bool {
    use std::os::fd::AsRawFd;
    let mut b = [0u8];
    // SAFETY: a plain system call reading at most one byte into `b`,
    // without taking it from the socket or waiting.
    let n = unsafe {
        libc::recv(
            s.as_raw_fd(),
            b.as_mut_ptr().cast(),
            1,
            libc::MSG_PEEK | libc::MSG_DONTWAIT,
        )
    };
    match n {
        0 => false,
        n if n > 0 => true,
        _ => std::io::Error::last_os_error().kind() == std::io::ErrorKind::WouldBlock,
    }
}

/// Names this process `name` in process lists (Linux's `comm`, at most
/// 15 bytes).
fn set_name(name: &std::ffi::CStr) {
    #[cfg(target_os = "linux")]
    // SAFETY: a plain system call with a NUL-terminated string.
    unsafe {
        libc::prctl(libc::PR_SET_NAME, name.as_ptr());
    }
    #[cfg(not(target_os = "linux"))]
    let _ = name;
}

#[cfg(target_os = "linux")]
fn bind() -> Option<(UnixListener, SocketAddr)> {
    use std::os::linux::net::SocketAddrExt;
    let name = format!(
        "retex-{}-{}",
        retex_kpath::process_id(),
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

/// A fingerprint and its parts, as sent between processes.
fn encode_fingerprint(out: &mut Vec<u8>, fp: &(Vec<(&'static str, u64)>, u64)) {
    out.extend_from_slice(&fp.1.to_le_bytes());
    out.push(fp.0.len() as u8);
    for (name, h) in &fp.0 {
        out.push(name.len() as u8);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&h.to_le_bytes());
    }
}

/// Reads what [`encode_fingerprint`] wrote.
fn read_fingerprint(s: &mut impl Read) -> Option<(Vec<(String, u64)>, u64)> {
    let mut b8 = [0; 8];
    s.read_exact(&mut b8).ok()?;
    let all = u64::from_le_bytes(b8);
    let mut n = [0];
    s.read_exact(&mut n).ok()?;
    let mut parts = Vec::new();
    for _ in 0..n[0] {
        s.read_exact(&mut n).ok()?;
        let mut name = vec![0; n[0].into()];
        s.read_exact(&mut name).ok()?;
        s.read_exact(&mut b8).ok()?;
        parts.push((
            String::from_utf8_lossy(&name).into_owned(),
            u64::from_le_bytes(b8),
        ));
    }
    Some((parts, all))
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
    /// While a pass resumed from a checkpoint runs: the previous build's
    /// checkpoints after that one.
    targets: Vec<Checkpoint>,
    /// The last pass's final checkpoint.
    final_cp: Option<Checkpoint>,
    /// While a pass resumed from a checkpoint runs: the previous build's
    /// final checkpoint, holding its output file.
    target_final: Option<Checkpoint>,
    /// The number of the current pass.
    pass: u64,
    /// The page the last build resumed after.
    resumed: u32,
}

impl Holder {
    /// Starts listening, and makes `engine` take checkpoints. `None` if
    /// page checkpoints are not available.
    pub fn new(engine: &mut Engine) -> Option<Holder> {
        if cap() == 0 {
            return None;
        }
        let (listener, addr) = bind()?;
        ADDR.set(addr).ok()?;
        engine.page_hook = Some(checkpoint);
        engine.final_hook = Some(final_checkpoint);
        let t = Instant::now();
        engine.prepare_fingerprints();
        if debug() {
            eprintln!("[passes] fingerprints prepared in {:?}", t.elapsed());
        }
        Some(Holder {
            listener,
            checkpoints: Vec::new(),
            targets: Vec::new(),
            final_cp: None,
            target_final: None,
            pass: 0,
            resumed: 0,
        })
    }

    /// Before a pass starts from the preamble snapshot: drops all
    /// checkpoints (their files may have changed), and numbers the pass
    /// (inherited by the forked process).
    pub fn start_pass(&mut self) {
        self.checkpoints.clear();
        self.final_cp = None;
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
        // Checkpoint processes connect in any order on a busy machine.
        self.checkpoints.sort_by_key(|c| c.page);
        // Those their pass dropped (killed) after they connected; then
        // at most the cap, the checkpoints of earlier builds included
        // (dropped, they exit).
        self.checkpoints.retain(|c| alive(&c.stream));
        thin(&mut self.checkpoints, cap());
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
        if kind == FINAL {
            self.final_cp = Some(Checkpoint { page, stream: s });
            return None;
        }
        Some((kind, page, s))
    }

    /// Resumes the build from the newest checkpoint still usable; returns
    /// the connection the resumed pass sends its result through, or `None`
    /// if no checkpoint is usable.
    /// The page the last build resumed after (0: `\begin{document}`).
    pub fn resumed_page(&self) -> u32 {
        self.resumed
    }

    pub fn resume(&mut self) -> Option<UnixStream> {
        // The checkpoints that connected after the pass ended (taken in
        // before the pass number changes, which would drop them).
        self.collect();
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
        self.targets = self.checkpoints.split_off(usable);
        // The previous build's output, kept by its final checkpoint for a
        // spliced output, before the resumed pass changes the file.
        // A match after the last page would leave nothing to reuse.
        if let Some(f) = &self.final_cp {
            self.targets.retain(|t| t.page < f.page);
        }
        self.target_final = self.final_cp.take().filter(|_| !self.targets.is_empty());
        if let Some(mut f) = self.target_final.take()
            && ask(&mut f.stream, SAVE, 0)
        {
            self.target_final = Some(f);
        }
        let c = self.checkpoints.last_mut()?;
        let page = c.page;
        self.resumed = page;
        if !ask(&mut c.stream, RESUME, self.pass) {
            self.checkpoints.pop();
            self.targets.clear();
            self.target_final = None;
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
                    if let Some((RESULT, p, mut s)) = self.add(s)
                        && p == page
                    {
                        // The pages it can compare its state at.
                        let mut msg = (self.targets.len() as u32).to_le_bytes().to_vec();
                        for t in &self.targets {
                            msg.extend_from_slice(&t.page.to_le_bytes());
                        }
                        if s.write_all(&msg).is_err() {
                            return None;
                        }
                        // The checkpoints before the one used take the
                        // text the resumed pass reads (it goes on while
                        // they do).
                        let n = self.checkpoints.len().saturating_sub(1);
                        let mut kept = Vec::with_capacity(n + 1);
                        for mut c in self.checkpoints.drain(..) {
                            if kept.len() == n || ask(&mut c.stream, RELOAD, 0) {
                                kept.push(c);
                            }
                        }
                        self.checkpoints = kept;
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

impl Holder {
    /// Serves a pass resumed from a checkpoint until it sends its result,
    /// read into `data`: compares its state with the previous build's, and
    /// from the first page where they agree on, has the previous build's
    /// final checkpoint write the output from the two. The resumed pass
    /// goes on to the end, writing its output under another name; then
    /// that replaces the spliced output if they differ. `started`: when
    /// the build started, for the report.
    pub fn serve(&mut self, mut conn: UnixStream, data: &mut Vec<u8>, started: Instant) {
        // The resumed pass's own output: where it is, its name.
        let mut diverted: Option<(PathBuf, PathBuf)> = None;
        let mut spliced = false;
        loop {
            let mut tag = [0];
            if conn.read_exact(&mut tag).is_err() {
                break;
            }
            if tag[0] == DONE {
                let _ = conn.read_to_end(data);
                break;
            }
            let mut page = [0; 4];
            let Some(theirs) = conn
                .read_exact(&mut page)
                .ok()
                .and_then(|()| read_fingerprint(&mut conn))
            else {
                break;
            };
            let page = u32::from_le_bytes(page);
            let ours = self
                .targets
                .iter_mut()
                .find(|t| t.page == page)
                .and_then(|t| {
                    let msg = [&[FINGERPRINT][..], &[0; 8]].concat();
                    t.stream.write_all(&msg).ok()?;
                    let fp = read_fingerprint(&mut t.stream)?;
                    let mut pos = [0; 8];
                    t.stream.read_exact(&mut pos).ok()?;
                    Some((fp, u64::from_le_bytes(pos)))
                });
            // The resumed pass compares no earlier page again.
            self.targets.retain(|t| t.page > page);
            let same = ours.as_ref().is_some_and(|o| o.0.1 == theirs.1);
            if debug() {
                match &ours {
                    _ if same => {
                        eprintln!("[passes] same state as the last build after page {page}")
                    }
                    Some((o, _)) => {
                        let differ: Vec<&str> =
                            o.0.iter()
                                .zip(&theirs.0)
                                .filter(|(a, b)| a.1 != b.1)
                                .map(|(a, _)| &a.0[..])
                                .collect();
                        eprintln!(
                            "[passes] state after page {page} differs from the last build's: {}",
                            differ.join(", ")
                        );
                    }
                    None => {}
                }
            }
            let splice = same && self.target_final.is_some();
            if conn.write_all(&[if splice { YES } else { NO }]).is_err() {
                break;
            }
            if !splice {
                continue;
            }
            // The resumed pass's output so far.
            let Some((to, first, prefix)) = read_prefix(&mut conn) else {
                break;
            };
            if conn.write_all(&[YES]).is_err() {
                break;
            }
            if to.as_os_str().is_empty() {
                continue;
            }
            diverted = Some((to.clone(), first));
            let cut = ours.map_or(0, |o| o.1);
            let mut msg = cut.to_le_bytes().to_vec();
            put_bytes(&mut msg, to.as_os_str().as_encoded_bytes());
            msg.extend_from_slice(&prefix);
            let mut cmd = vec![SPLICE];
            cmd.extend_from_slice(&(msg.len() as u64).to_le_bytes());
            cmd.extend_from_slice(&msg);
            if let Some(mut f) = self.target_final.take() {
                let mut reply = [0];
                spliced = f.stream.write_all(&cmd).is_ok()
                    && f.stream.read_exact(&mut reply).is_ok()
                    && reply[0] == YES;
            }
            self.targets.clear();
            if spliced && let Some((_, name)) = &diverted {
                let name = name.strip_prefix(".").unwrap_or(name).display();
                crate::progress::note(&format!(
                    "{name} written with the pages after page {page} as in the last build; \
                     checking them"
                ));
                if crate::report::config().verbose {
                    crate::progress::clear();
                    eprintln!(
                        "retex: wrote {name} in {:.2} s, the pages after page {page} as in the \
                         last build; checking them",
                        started.elapsed().as_secs_f64()
                    );
                }
            }
        }
        self.targets.clear();
        self.target_final = None;
        // The resumed pass's output replaces the spliced one if they
        // differ.
        if let Some((to, name)) = diverted {
            let same = spliced
                && std::fs::read(&to)
                    .ok()
                    .is_some_and(|a| std::fs::read(&name).ok() == Some(a));
            if same {
                let _ = std::fs::remove_file(&to);
            } else {
                if spliced {
                    crate::report::build_note(format!(
                        "the pages reused from the last build differ from this build's; rewrote {}",
                        name.strip_prefix(".").unwrap_or(&name).display()
                    ));
                }
                let _ = std::fs::rename(&to, &name);
            }
        }
    }
}

/// Appends a length-prefixed byte string.
fn put_bytes(out: &mut Vec<u8>, b: &[u8]) {
    out.extend_from_slice(&(b.len() as u64).to_le_bytes());
    out.extend_from_slice(b);
}

/// Reads a length-prefixed byte string.
fn get_bytes(s: &mut impl Read) -> Option<Vec<u8>> {
    let mut n = [0; 8];
    s.read_exact(&mut n).ok()?;
    let mut b = vec![0; usize::try_from(u64::from_le_bytes(n)).ok()?];
    s.read_exact(&mut b).ok()?;
    Some(b)
}

fn path_of(b: Vec<u8>) -> PathBuf {
    use std::os::unix::ffi::OsStringExt;
    PathBuf::from(std::ffi::OsString::from_vec(b))
}

/// Reads a [`PREFIX`] message: where the output went, its first name and
/// the prefix.
fn read_prefix(s: &mut impl Read) -> Option<(PathBuf, PathBuf, Vec<u8>)> {
    let mut tag = [0];
    s.read_exact(&mut tag).ok()?;
    if tag[0] != PREFIX {
        return None;
    }
    let to = path_of(get_bytes(s)?);
    let first = path_of(get_bytes(s)?);
    Some((to, first, get_bytes(s)?))
}

/// Sends a command to a checkpoint; returns whether it answered yes.
fn ask(s: &mut UnixStream, cmd: u8, arg: u64) -> bool {
    let mut msg = vec![cmd];
    msg.extend_from_slice(&arg.to_le_bytes());
    let mut reply = [0];
    s.write_all(&msg).is_ok() && s.read_exact(&mut reply).is_ok() && reply[0] == YES
}

/// The page hook: compares the state with the previous build's if it has
/// a checkpoint after this page, and takes a checkpoint if the last one
/// is old enough.
fn checkpoint(engine: &mut Engine) {
    let page = engine.total_pages;
    if TARGETS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .contains(&page)
    {
        if let Some(d) = std::env::var_os("RETEX_DEBUG_FINGERPRINT") {
            let _ = std::fs::write(
                std::path::Path::new(&d).join(format!("new-{page}.txt")),
                engine.fingerprint_dump(),
            );
        }
        let mut msg = vec![CONVERGE];
        msg.extend_from_slice(&page.to_le_bytes());
        encode_fingerprint(&mut msg, &engine.fingerprint());
        if snapshot::ask_holder(&msg) == Some(YES) {
            // The state is the previous build's: the holder has the rest
            // of the output written from it, while this pass goes on to
            // check it, under another name.
            converged(engine);
        }
    }
    {
        let last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        let spacing = spacing() * (1 << DOUBLED.load(Ordering::Relaxed).min(16));
        if last.is_some_and(|t| t.elapsed() < spacing) {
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
            let mut kids = KIDS.lock().unwrap_or_else(|e| e.into_inner());
            kids.push(pid);
            if kids.len() > cap() {
                for pid in thin(&mut kids, cap()) {
                    // SAFETY: plain system calls on a child of this
                    // process, which waits for its holder's commands.
                    unsafe {
                        libc::kill(pid, libc::SIGKILL);
                        libc::waitpid(pid, std::ptr::null_mut(), 0);
                    }
                }
                DOUBLED.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
    crate::progress::resume();
}

/// After the holder found the state the same as the previous build's:
/// moves the output file aside and tells the holder where, with what it
/// holds so far.
fn converged(engine: &mut Engine) {
    TARGETS.lock().unwrap_or_else(|e| e.into_inner()).clear();
    let mut msg = vec![PREFIX];
    let moved = engine.backend.as_mut().and_then(|b| {
        let (_, first) = b.output_file()?;
        let prefix = b.prefix()?;
        let mut to = first.clone().into_os_string();
        to.push(format!(".{}.retex", retex_kpath::process_id()));
        let to = PathBuf::from(to);
        b.divert(&to).ok()?;
        Some((to, first, prefix))
    });
    match moved {
        Some((to, first, prefix)) => {
            put_bytes(&mut msg, to.as_os_str().as_encoded_bytes());
            put_bytes(&mut msg, first.as_os_str().as_encoded_bytes());
            put_bytes(&mut msg, &prefix);
        }
        None => {
            for _ in 0..3 {
                put_bytes(&mut msg, b"");
            }
        }
    }
    let _ = snapshot::ask_holder(&msg);
}

/// The final hook: once the run is over, before its output file is
/// finished, takes a final checkpoint, from which the holder can have a
/// later build's output spliced with this one's.
fn final_checkpoint(engine: &mut Engine) {
    if engine.total_pages == 0
        || engine
            .backend
            .as_ref()
            .and_then(|b| b.output_file())
            .is_none()
    {
        return;
    }
    crate::progress::suspend();
    // Flushes the output files and waits for the PDF streams being
    // compressed.
    let _ = engine.snapshot_outputs();
    if snapshot::fork_safe() {
        snapshot::flush_all();
        // SAFETY: as in `checkpoint`.
        let pid = unsafe { libc::fork() };
        if pid == 0 {
            wait_final(engine);
        }
    }
    crate::progress::resume();
}

/// In the final checkpoint: waits for the holder's commands; never
/// returns.
fn wait_final(engine: &mut Engine) -> ! {
    snapshot::close_result_pipe();
    set_name(c"retex-checkpt");
    let page = engine.total_pages;
    let Some(mut s) = connect(FINAL, page) else {
        std::process::exit(0)
    };
    // The output file's content up to the end of this run, once saved.
    let mut saved: Option<Vec<u8>> = None;
    loop {
        let mut cmd = [0; 9];
        if s.read_exact(&mut cmd).is_err() {
            std::process::exit(0);
        }
        match cmd[0] {
            SAVE => {
                saved = engine.backend.as_mut().and_then(|b| {
                    let len = retex_pdf::Prefix::decode(&b.prefix()?)?.len;
                    let (_, first) = b.output_file()?;
                    let mut data = std::fs::read(first).ok()?;
                    if (data.len() as u64) < len {
                        return None;
                    }
                    data.truncate(len as usize);
                    Some(data)
                });
                let _ = s.write_all(&[if saved.is_some() { YES } else { NO }]);
            }
            SPLICE => {
                let n = u64::from_le_bytes(cmd[1..].try_into().unwrap_or_default());
                let mut msg = vec![0; usize::try_from(n).unwrap_or(0)];
                let ok = s.read_exact(&mut msg).is_ok()
                    && saved
                        .as_deref()
                        .is_some_and(|saved| splice(engine, &msg, saved));
                let _ = s.write_all(&[if ok { YES } else { NO }]);
                std::process::exit(0);
            }
            _ => std::process::exit(0),
        }
    }
}

/// In the final checkpoint: writes the output spliced from the other
/// run's prefix and this run's output from the cut on (see [`SPLICE`]),
/// in a temporary file that then replaces the output file. Nothing else
/// is written: the other run writes the log and the other files.
fn splice(engine: &mut Engine, msg: &[u8], saved: &[u8]) -> bool {
    let mut r = msg;
    let Some(cut) = r
        .get(..8)
        .and_then(|b| b.try_into().ok())
        .map(u64::from_le_bytes)
    else {
        return false;
    };
    r = &r[8..];
    let Some(from) = get_bytes(&mut r).map(path_of) else {
        return false;
    };
    let prefix = r;
    let Some((_, first)) = engine.backend.as_ref().and_then(|b| b.output_file()) else {
        return false;
    };
    let mut tmp = first.clone().into_os_string();
    tmp.push(format!(".{}.retex", retex_kpath::process_id()));
    let tmp = PathBuf::from(tmp);
    engine.printer.set_log(Box::new(std::io::sink()));
    engine.printer.term_quiet = true;
    let ok = engine
        .backend
        .as_mut()
        .is_some_and(|b| b.splice(prefix, &from, saved, cut, &tmp).is_ok())
        && engine.finish_pdf_only()
        && std::fs::rename(&tmp, &first).is_ok();
    if !ok {
        let _ = std::fs::remove_file(&tmp);
    }
    ok
}

/// In the checkpoint: waits for commands from the holder. Returns only in
/// a pass resumed from it.
fn wait(engine: &mut Engine, outputs: &[retex_engine::snapshot::OpenOutput]) {
    // The pass goes on and sends its result; this process does not.
    snapshot::close_result_pipe();
    set_name(c"retex-checkpt");
    // The pass's other checkpoints are not this process's children.
    KIDS.lock().unwrap_or_else(|e| e.into_inner()).clear();
    let page = engine.total_pages;
    let Some(mut s) = connect(CHECKPOINT, page) else {
        std::process::exit(0)
    };
    let inputs = snapshot::Inputs::of(engine);
    loop {
        let mut cmd = [0; 9];
        if s.read_exact(&mut cmd).is_err()
            || ![QUERY, RESUME, RELOAD, FINGERPRINT].contains(&cmd[0])
        {
            // The holder dropped this checkpoint, or is gone.
            std::process::exit(0);
        }
        if cmd[0] == FINGERPRINT {
            let pos = engine
                .backend
                .as_mut()
                .and_then(|b| b.prefix())
                .and_then(|p| retex_pdf::Prefix::decode(&p))
                .map_or(0, |p| p.len);
            if let Some(d) = std::env::var_os("RETEX_DEBUG_FINGERPRINT") {
                let _ = std::fs::write(
                    std::path::Path::new(&d).join(format!("old-{page}.txt")),
                    engine.fingerprint_dump(),
                );
            }
            let mut msg = Vec::new();
            encode_fingerprint(&mut msg, &engine.fingerprint());
            msg.extend_from_slice(&pos.to_le_bytes());
            if s.write_all(&msg).is_err() {
                std::process::exit(0);
            }
            continue;
        }
        if cmd[0] == RELOAD {
            // Valid as the checkpoint the build resumed from is, which comes
            // later; not checked again, as the resumed pass is rewriting the
            // files it writes (the `.aux` file it read).
            let ok = match engine.reloaded_inputs() {
                Ok(r) => {
                    engine.reload_inputs(r);
                    true
                }
                Err(_) => false,
            };
            let _ = s.write_all(&[if ok { YES } else { NO }]);
            continue;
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
            set_name(c"retex");
            DOUBLED.store(0, Ordering::Relaxed);
            PASS.store(
                u64::from_le_bytes(cmd[1..].try_into().unwrap_or_default()),
                Ordering::Relaxed,
            );
            *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
            let Some(mut result) = connect(RESULT, page) else {
                std::process::exit(1)
            };
            // The pages where the previous build has checkpoints.
            let mut n = [0; 4];
            if result.read_exact(&mut n).is_err() {
                std::process::exit(1);
            }
            let mut targets = Vec::new();
            for _ in 0..u32::from_le_bytes(n) {
                if result.read_exact(&mut n).is_err() {
                    std::process::exit(1);
                }
                targets.push(u32::from_le_bytes(n));
            }
            *TARGETS.lock().unwrap_or_else(|e| e.into_inner()) = targets;
            snapshot::set_result_pipe(result.into());
            if debug() {
                eprintln!("[passes] pass 1 resumes {}", place(page));
            }
            if let Err(e) = engine.resume_outputs(outputs) {
                eprintln!("retex: cannot reopen output files: {e}");
                std::process::exit(1);
            }
            engine.reload_inputs(reload);
            // Files may have appeared since the checkpoint read the
            // directories of the search paths.
            engine.forget_disk();
            crate::progress::enable();
            crate::progress::start_pass(1, "");
            crate::progress::set_pages(page);
            return;
        }
        // This checkpoint stays, with the text the resumed pass reads.
        if pid > 0
            && let Ok(r) = engine.reloaded_inputs()
        {
            engine.reload_inputs(r);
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
