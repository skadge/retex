//! Preamble snapshots: later passes resume where LaTeX begins the
//! document instead of running the preamble again.
//!
//! Everything a pass does before `\begin{document}` is the same in every
//! pass, as long as the files it read are unchanged: LaTeX reads the
//! auxiliary files only when the document begins. When the engine reaches
//! that point in the first pass ([`Engine::snapshot_hook`]), the process
//! forks. The child finishes the pass and sends its result through a
//! pipe; the parent keeps the snapshot. For each further pass it forks
//! again, and the new child continues from the snapshot. The parent never
//! returns into its own engine: it runs the driver and exits.
//!
//! Output files open at the snapshot (the log, `\openout` streams, and the
//! PDF when the preamble wrote a form or an image with `\immediate`) are
//! flushed before the fork and reopened by each resumed pass, cut back to
//! their length at the snapshot. The snapshot is not used (the driver
//! falls back to complete passes) if a file read before it has changed,
//! or if a file written before it no longer starts with what was written.
//! The job's own PDF is the exception: what a package learns about the
//! previous output in the preamble (hyperxmp's approximate byte count)
//! comes from the output that existed when the snapshot was taken.
//! No snapshot is taken if pages were shipped out or other threads run
//! (besides the main thread waiting for the engine's).

#![allow(unsafe_code)] // audited: see ARCHITECTURE.md

use std::io::{Read, Write};
use std::os::fd::FromRawFd;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI32, Ordering};

use retex_engine::Engine;
use retex_engine::diag::{Diagnostic, Severity};

use crate::driver::{Driver, Next};
use crate::pass::PassResult;

/// In a pass resumed from a snapshot: the pipe to the process holding it.
static RESULT_PIPE: AtomicI32 = AtomicI32::new(-1);

/// Whether [`RESULT_PIPE`] is a connection to the holder (a pass resumed
/// from a page checkpoint), which also carries questions: the result is
/// then tagged.
static RESULT_SOCKET: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether this process is a pass resumed from (or continuing after) a
/// snapshot.
pub fn is_resumed() -> bool {
    RESULT_PIPE.load(Ordering::Relaxed) >= 0
}

fn debug() -> bool {
    std::env::var_os("RETEX_DEBUG_PASSES").is_some()
}

/// Sends the pass result to the process holding the snapshot and exits.
pub fn send_result(result: &PassResult) -> ! {
    // The process holding the snapshot reports; the line is off by then.
    crate::progress::suspend();
    let fd = RESULT_PIPE.load(Ordering::Relaxed);
    // SAFETY: the descriptor is the write end of the pipe created before
    // the fork, owned by this process and used only here.
    let mut pipe = unsafe { std::fs::File::from_raw_fd(fd) };
    if RESULT_SOCKET.load(Ordering::Relaxed) {
        let _ = pipe.write_all(&[crate::pages::DONE]);
    }
    let _ = pipe.write_all(&encode(result));
    drop(pipe);
    let _ = std::io::stdout().flush();
    std::process::exit(0)
}

/// The snapshot hook for the first pass, driving later passes with
/// `driver`.
pub fn hook(driver: Driver) -> retex_engine::snapshot::Hook {
    Box::new(move |engine| take(engine, driver))
}

pub(crate) use crate::snapinputs::Inputs;

/// The number of threads of this process, if known.
#[cfg(not(target_os = "macos"))]
fn threads() -> Option<usize> {
    std::fs::read_dir("/proc/self/task").ok().map(|d| d.count())
}

/// The number of threads of this process, if known.
#[cfg(target_os = "macos")]
fn threads() -> Option<usize> {
    // SAFETY: a plain C structure of integers, for which zero is valid.
    let mut info: libc::proc_taskinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_taskinfo>() as libc::c_int;
    // SAFETY: `info` is a writable buffer of `size` bytes for the call.
    let n = unsafe {
        libc::proc_pidinfo(
            libc::getpid(),
            libc::PROC_PIDTASKINFO,
            0,
            (&raw mut info).cast(),
            size,
        )
    };
    (n == size).then_some(info.pti_threadnum as usize)
}

/// Whether the engine's thread is the only one working, so that the
/// process can fork, and the document's Lua has no socket open: the
/// passes forked from a snapshot or a page checkpoint would share the
/// connection, and the first to end the conversation (pyluatex stops its
/// Python server when the document ends) would leave the others without
/// it. The passes then run in full, each with its own connections.
pub(crate) fn fork_safe() -> bool {
    if retex_lua::open_sockets() > 0 {
        if debug() {
            eprintln!("[passes] no fork: a Lua socket is open");
        }
        return false;
    }
    let own = if ENGINE_THREAD_PROCESS.load(Ordering::Relaxed) == retex_kpath::process_id() {
        2
    } else {
        1
    };
    // Unknown: no fork.
    threads() == Some(own)
}

/// Writes out what is buffered for stdout, stderr and C streams (Lua's io
/// library), so that a forked process does not inherit unwritten buffers.
pub(crate) fn flush_all() {
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    // SAFETY: flushing all C streams.
    unsafe { libc::fflush(std::ptr::null_mut()) };
}

/// A byte shared by this process and the processes it forks after the
/// first call (an anonymous shared mapping, never unmapped): what one
/// pass learns that the passes forked later need, the answer to the
/// download question (see `texlive::confirm`). `None` if the system
/// gives no mapping.
pub(crate) fn shared_byte() -> Option<&'static std::sync::atomic::AtomicU8> {
    static ADDR: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    let addr = *ADDR.get_or_init(|| {
        // SAFETY: a new anonymous mapping, at an address the system
        // chooses; no memory of the process is touched.
        let p = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                1,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED | libc::MAP_ANON,
                -1,
                0,
            )
        };
        if p == libc::MAP_FAILED { 0 } else { p as usize }
    });
    // SAFETY: the mapping is readable, writable, page-aligned and filled
    // with zeros (a valid `AtomicU8`), and stays for the life of the
    // process; it is only accessed atomically.
    (addr != 0).then(|| unsafe { &*(addr as *const std::sync::atomic::AtomicU8) })
}

/// In a page checkpoint: closes this process's copy of the pipe of the
/// pass it was forked from (the process holding the snapshot reads it to
/// its end).
pub(crate) fn close_result_pipe() {
    let fd = RESULT_PIPE.swap(-1, Ordering::Relaxed);
    if fd >= 0 {
        // SAFETY: the descriptor is owned by this process and not used
        // again.
        unsafe { libc::close(fd) };
    }
}

/// In a pass resumed from a page checkpoint: the connection its result
/// goes through.
pub(crate) fn set_result_pipe(fd: std::os::fd::OwnedFd) {
    use std::os::fd::IntoRawFd;
    RESULT_PIPE.store(fd.into_raw_fd(), Ordering::Relaxed);
    RESULT_SOCKET.store(true, Ordering::Relaxed);
}

/// In a pass resumed from a page checkpoint: sends `msg` to the holder
/// and returns its one-byte answer.
pub(crate) fn ask_holder(msg: &[u8]) -> Option<u8> {
    let fd = RESULT_PIPE.load(Ordering::Relaxed);
    if fd < 0 || !RESULT_SOCKET.load(Ordering::Relaxed) {
        return None;
    }
    // SAFETY: the descriptor is the connection set by `set_result_pipe`,
    // owned by this process; `ManuallyDrop` keeps it open.
    let mut conn = std::mem::ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(fd) });
    conn.write_all(msg).ok()?;
    let mut reply = [0];
    conn.read_exact(&mut reply).ok()?;
    Some(reply[0])
}

/// The process whose engine runs on its own thread while the main thread
/// only waits for it ([`crate::ENGINE_STACK`]), 0 if none: that thread
/// holds no locks, so forking is as safe as in a single-threaded process.
/// A forked process has the engine's thread only.
pub static ENGINE_THREAD_PROCESS: std::sync::atomic::AtomicU32 =
    std::sync::atomic::AtomicU32::new(0);

fn take(engine: &mut Engine, driver: Driver) {
    // The spinner's thread stops while the process forks; the pass that
    // goes on starts it again.
    crate::progress::suspend();
    take_snapshot(engine, driver);
    crate::progress::resume();
}

fn take_snapshot(engine: &mut Engine, mut driver: Driver) {
    if engine.total_pages > 0 || !fork_safe() {
        return;
    }
    let outputs = engine.snapshot_outputs();
    let inputs = Inputs::of(engine);
    flush_all();
    if debug() {
        eprintln!("[passes] snapshot at \\begin{{document}}");
    }
    // With `--watch`, passes also take checkpoints after their pages (not
    // for SVG or OpenDocument output, which replaces the PDF they
    // continue).
    let converted = driver
        .args
        .output_format
        .is_some_and(|f| f == crate::cmdline::OutputFormat::Svg || f.is_odf());
    let mut pages = if driver.watch && !converted {
        crate::pages::Holder::new(engine)
    } else {
        None
    };
    let mut first = true;
    // New contents of the files being read, for the next resumed pass.
    let mut reload = None;
    // Whether the next pass may resume from a page checkpoint: the first
    // pass of a new build.
    let mut from_page = false;
    loop {
        // A new build (`--watch`) started the spinner again in this
        // process; the pass forked next draws it.
        crate::progress::suspend();
        // A pass resumed from the snapshot (or a page checkpoint) writes
        // on into the files open then, which must still be there.
        if !first && !engine.outputs_intact(&outputs) {
            if debug() {
                eprintln!("[passes] snapshot not usable: an output file was removed");
            }
            give_up(&mut driver);
        }
        let resumed = if from_page {
            pages.as_mut().and_then(crate::pages::Holder::resume)
        } else {
            None
        };
        from_page = false;
        let mut data = Vec::new();
        // Where the first pass of a build resumed.
        if driver.pass == 1 {
            driver.resumed = match (&resumed, pages.as_ref()) {
                (Some(_), Some(p)) => Some(p.resumed_page()),
                _ if !first => Some(0),
                _ => None,
            };
        }
        if let Some(conn) = resumed {
            if let Some(p) = pages.as_mut() {
                p.serve(conn, &mut data, driver.started);
            }
        } else {
            if let Some(p) = pages.as_mut() {
                p.start_pass();
            }
            if fork_pass(
                engine,
                &mut driver,
                &outputs,
                reload.take(),
                first,
                &mut data,
            ) {
                // In the pass: it goes on.
                return;
            }
            first = false;
        }
        if let Some(p) = pages.as_mut() {
            p.collect();
        }
        let result = match decode(&data) {
            Some(r) => r,
            // A cancelled pass that did not stop in time was killed.
            None if retex_engine::INTERRUPT.load(std::sync::atomic::Ordering::Relaxed) => {
                PassResult {
                    code: crate::pass::CANCELLED,
                    ..PassResult::default()
                }
            }
            None => {
                eprintln!("retex: pass {} ended abnormally", driver.pass);
                std::process::exit(1);
            }
        };
        match driver.after_pass(result, &[]) {
            Next::Rerun => {}
            // In the pdfTeX identity, from the start: the snapshot is
            // LuaTeX's.
            Next::Restart => give_up(&mut driver),
            Next::Done(code) => {
                if !driver.watch {
                    let _ = std::io::stdout().flush();
                    std::process::exit(i32::from(code));
                }
                match crate::watch::wait(&crate::watch::Stamps::of(&driver.inputs)) {
                    crate::watch::Event::Changed(p) => driver.changed = Some(p),
                    crate::watch::Event::Enter => crate::watch::restart(None),
                }
                driver.new_build();
                // A `.bib` file edited alone: the tool runs before the
                // pass, which then reads the new `.bbl` file (and resumes
                // from the snapshot only if what it read before is the
                // same).
                driver.bibliography_first();
                from_page = true;
            }
        }
        // The next pass resumes from the snapshot if what was read before
        // it is unchanged; the files being read may have grown or changed
        // after the part already read.
        let usable = match inputs.changed() {
            Some(p) => Err(p.clone()),
            None => engine.reloaded_inputs(),
        };
        match usable {
            Ok(r) => reload = Some(r),
            Err(p) => {
                if debug() {
                    eprintln!("[passes] snapshot not usable: {} changed", p.display());
                }
                give_up(&mut driver);
            }
        }
    }
}

/// Forks a pass from the snapshot (`first`: the first one) and reads its
/// result into `data`. Returns `true` in the pass, which goes on (or, for
/// the first, if the process cannot fork).
fn fork_pass(
    engine: &mut Engine,
    driver: &mut Driver,
    outputs: &[retex_engine::snapshot::OpenOutput],
    reload: Option<retex_engine::snapshot::Reload>,
    first: bool,
    data: &mut Vec<u8>,
) -> bool {
    let mut fds = [0; 2];
    // SAFETY: plain system calls; the child continues with a copy of
    // this process's only working thread (see `take`).
    let pid = unsafe {
        if libc::pipe(fds.as_mut_ptr()) != 0 {
            -1
        } else {
            libc::fork()
        }
    };
    if pid < 0 {
        if first {
            return true; // no snapshot: the pass continues normally
        }
        give_up(driver);
    }
    if pid == 0 {
        // This is the pass: it forwards a cancel to nobody.
        crate::serve::pass_ended();
        // SAFETY: closing the read end, which the child does not use.
        unsafe { libc::close(fds[0]) };
        RESULT_PIPE.store(fds[1], Ordering::Relaxed);
        if !first && debug() {
            eprintln!("[passes] pass {} resumes from the snapshot", driver.pass);
        }
        if let Err(e) = engine.resume_outputs(outputs) {
            eprintln!("retex: cannot reopen output files: {e}");
            std::process::exit(1);
        }
        if let Some(r) = reload {
            engine.reload_inputs(r);
        }
        // A later pass, or a rebuild of `--watch`: files may have appeared
        // since the snapshot read the directories of the search paths.
        if !first {
            engine.forget_disk();
        }
        return true;
    }
    crate::serve::set_pass(pid);
    // SAFETY: closing the write end in the parent; the read end becomes
    // a File that closes it when dropped.
    unsafe {
        libc::close(fds[1]);
        let _ = std::fs::File::from_raw_fd(fds[0]).read_to_end(data);
        libc::waitpid(pid, std::ptr::null_mut(), 0);
    }
    crate::serve::pass_ended();
    false
}

/// Continues without the snapshot: with `--watch`, starts again (taking a
/// new snapshot); otherwise runs the remaining passes completely.
fn give_up(driver: &mut Driver) -> ! {
    if driver.watch {
        crate::watch::restart(driver.changed.as_deref());
    }
    let code = driver.run(false);
    let _ = std::io::stdout().flush();
    std::process::exit(i32::from(code))
}

// ---------------------------------------------------------------------
// Pass results through the pipe

struct Enc(Vec<u8>);

impl Enc {
    fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn bytes(&mut self, b: &[u8]) {
        self.u64(b.len() as u64);
        self.0.extend_from_slice(b);
    }
    fn str(&mut self, s: &str) {
        self.bytes(s.as_bytes());
    }
    fn path(&mut self, p: &std::path::Path) {
        use std::os::unix::ffi::OsStrExt;
        self.bytes(p.as_os_str().as_bytes());
    }
    fn opt<T>(&mut self, v: &Option<T>, f: impl FnOnce(&mut Self, &T)) {
        match v {
            Some(x) => {
                self.0.push(1);
                f(self, x);
            }
            None => self.0.push(0),
        }
    }
}

struct Dec<'a>(&'a [u8]);

impl Dec<'_> {
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        if self.0.len() < n {
            return None;
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Some(a)
    }
    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }
    fn u64(&mut self) -> Option<u64> {
        self.take(8)
            .map(|b| u64::from_le_bytes(b.try_into().unwrap()))
    }
    fn bytes(&mut self) -> Option<Vec<u8>> {
        let n = usize::try_from(self.u64()?).ok()?;
        self.take(n).map(<[u8]>::to_vec)
    }
    fn str(&mut self) -> Option<String> {
        String::from_utf8(self.bytes()?).ok()
    }
    fn path(&mut self) -> Option<PathBuf> {
        use std::os::unix::ffi::OsStringExt;
        Some(PathBuf::from(std::ffi::OsString::from_vec(self.bytes()?)))
    }
    fn opt<T>(&mut self, f: impl FnOnce(&mut Self) -> Option<T>) -> Option<Option<T>> {
        match self.u8()? {
            0 => Some(None),
            _ => f(self).map(Some),
        }
    }
    fn vec<T>(&mut self, mut f: impl FnMut(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        let n = self.u64()?;
        (0..n).map(|_| f(self)).collect()
    }
}

fn encode(r: &PassResult) -> Vec<u8> {
    let mut e = Enc(Vec::new());
    e.0.push(r.code);
    e.u64(r.changed.len() as u64);
    for p in &r.changed {
        e.path(p);
    }
    e.u64(r.written.len() as u64);
    for (p, h) in &r.written {
        e.path(p);
        e.u64(*h);
    }
    e.str(&r.job);
    e.u64(r.read.len() as u64);
    for (p, h) in &r.read {
        e.path(p);
        e.opt(h, |e, h| e.u64(*h));
    }
    e.u64(r.diagnostics.len() as u64);
    for d in &r.diagnostics {
        e.0.push(match d.severity {
            Severity::Error => 0,
            Severity::Warning => 1,
            Severity::Note => 2,
        });
        e.opt(&d.origin, |e, s| e.str(s));
        e.str(&d.message);
        e.opt(&d.file, |e, s| e.str(s));
        e.opt(&d.line, |e, l| e.u64(u64::from(*l)));
        e.opt(&d.source, |e, s| e.str(s));
        e.opt(&d.column, |e, c| e.u64(*c as u64));
        e.u64(d.help.len() as u64);
        for h in &d.help {
            e.str(h);
        }
        e.u64(d.notes.len() as u64);
        for n in &d.notes {
            e.str(n);
        }
        e.u64(d.facts.len() as u64);
        for (k, v) in &d.facts {
            e.str(k);
            e.str(v);
        }
    }
    e.u64(r.shown_errors.len() as u64);
    for (m, f, l) in &r.shown_errors {
        e.str(m);
        e.opt(f, |e, s| e.str(s));
        e.opt(l, |e, l| e.u64(u64::from(*l)));
    }
    e.0.push(u8::from(r.prompted));
    e.opt(&r.output, |e, (name, pages, bytes)| {
        e.str(name);
        e.u64(u64::from(*pages));
        e.u64(*bytes);
    });
    e.str(&r.log);
    e.u64(r.watched.len() as u64);
    for p in &r.watched {
        e.path(p);
    }
    e.opt(&r.format, |e, p| e.path(p));
    e.opt(&r.symbols, |e, s| e.str(s));
    e.opt(&r.synctex, |e, s| e.bytes(s));
    e.u64(r.images.len() as u64);
    for i in &r.images {
        e.u64(u64::from(i.obj));
        e.str(&i.path);
        e.opt(&i.file, |e, f| e.str(f));
        e.opt(&i.line, |e, l| e.u64(u64::from(*l)));
    }
    e.u64(r.indexes.len() as u64);
    for (input, output) in &r.indexes {
        e.str(input);
        e.str(output);
    }
    e.u64(r.languages.len() as u64);
    for l in &r.languages {
        e.str(&l.name);
        e.str(&l.package);
        e.str(&l.file);
    }
    e.0
}

fn decode(data: &[u8]) -> Option<PassResult> {
    let mut d = Dec(data);
    let code = d.u8()?;
    let changed = d.vec(Dec::path)?;
    let written = d.vec(|d| Some((d.path()?, d.u64()?)))?;
    let job = d.str()?;
    let read = d.vec(|d| Some((d.path()?, d.opt(Dec::u64)?)))?;
    let diagnostics = d.vec(|d| {
        let severity = match d.u8()? {
            0 => Severity::Error,
            1 => Severity::Warning,
            _ => Severity::Note,
        };
        let mut x = Diagnostic::new(severity, String::new());
        x.origin = d.opt(Dec::str)?;
        x.message = d.str()?;
        x.file = d.opt(Dec::str)?;
        x.line = d.opt(|d| d.u64().map(|l| l as u32))?;
        x.source = d.opt(Dec::str)?;
        x.column = d.opt(|d| d.u64().map(|c| c as usize))?;
        x.help = d.vec(Dec::str)?;
        x.notes = d.vec(Dec::str)?;
        x.facts = d.vec(|d| Some((d.str()?, d.str()?)))?;
        Some(x)
    })?;
    let shown_errors = d.vec(|d| {
        Some((
            d.str()?,
            d.opt(Dec::str)?,
            d.opt(|d| d.u64().map(|l| l as u32))?,
        ))
    })?;
    let prompted = d.u8()? != 0;
    let output = d.opt(|d| Some((d.str()?, d.u64()? as u32, d.u64()?)))?;
    let log = d.str()?;
    let watched = d.vec(Dec::path)?;
    let format = d.opt(Dec::path)?;
    let symbols = d.opt(Dec::str)?;
    let synctex = d.opt(Dec::bytes)?;
    let images = d.vec(|d| {
        Some(crate::preflight::ImageSource {
            obj: d.u64()? as u32,
            path: d.str()?,
            file: d.opt(Dec::str)?,
            line: d.opt(|d| d.u64().map(|l| l as u32))?,
        })
    })?;
    let indexes = d.vec(|d| Some((d.str()?, d.str()?)))?;
    let languages = d.vec(|d| {
        Some(retex_texlive::generated::LeftOut {
            name: d.str()?,
            package: d.str()?,
            file: d.str()?,
        })
    })?;
    Some(PassResult {
        languages,
        synctex,
        images,
        format,
        watched,
        code,
        changed,
        written,
        job,
        read,
        diagnostics,
        shown_errors,
        prompted,
        output,
        log,
        // Profiles are of passes that are not resumed.
        profile: None,
        tools: Vec::new(),
        symbols,
        indexes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_round_trip() {
        let mut diag = Diagnostic::new(Severity::Warning, "Overfull \\hbox");
        diag.file = Some("./a.tex".into());
        diag.line = Some(12);
        diag.help = vec!["one".into(), "two".into()];
        diag.facts = vec![("token".into(), "_".into())];
        let r = PassResult {
            code: 1,
            changed: vec!["/x/a.aux".into()],
            written: vec![("/x/a.aux".into(), 42)],
            job: "a".into(),
            read: vec![("/x/a.tex".into(), Some(7)), ("/x/a.toc".into(), None)],
            diagnostics: vec![diag],
            shown_errors: vec![("x".into(), Some("./a.tex".into()), Some(3))],
            prompted: true,
            output: Some(("a.pdf".into(), 3, 1234)),
            log: "a.log".into(),
            watched: vec!["/x/f.png".into()],
            format: Some("/x/lualatex.fmt".into()),
            profile: None,
            tools: Vec::new(),
            symbols: Some("{}".into()),
            synctex: Some(b"SyncTeX Version:1\n".to_vec()),
            images: vec![crate::preflight::ImageSource {
                obj: 7,
                path: "a.png".into(),
                file: Some("./a.tex".into()),
                line: Some(4),
            }],
            indexes: vec![("ndx".into(), "nnd".into())],
            languages: vec![retex_texlive::generated::LeftOut {
                name: "ngerman".into(),
                package: "hyphen-german".into(),
                file: "loadhyph-de-1996.tex".into(),
            }],
        };
        let back = decode(&encode(&r)).unwrap();
        assert_eq!(encode(&back), encode(&r));
        assert!(decode(&encode(&r)[..20]).is_none());
    }

    #[test]
    fn shared_byte_is_seen_by_the_parent() {
        use std::sync::atomic::Ordering;
        let b = super::shared_byte().expect("a shared mapping");
        b.store(0, Ordering::Relaxed);
        // SAFETY: the child only stores to the mapping and exits.
        let pid = unsafe { libc::fork() };
        assert!(pid >= 0);
        if pid == 0 {
            b.store(2, Ordering::Relaxed);
            // SAFETY: ends the child without running the harness's code.
            unsafe { libc::_exit(0) };
        }
        // SAFETY: waits for the child just forked.
        unsafe { libc::waitpid(pid, std::ptr::null_mut(), 0) };
        assert_eq!(b.load(Ordering::Relaxed), 2);
    }
}
