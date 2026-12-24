//! Preamble snapshots in the browser, where there is no `fork` (see
//! `snapshot.rs` for the native ones): memory images.
//!
//! The first pass of a build that may need more stops at the top of its
//! main loop once `\begin{document}` has begun (nothing of the engine's
//! own is then on the call stack), records what it read and wrote so far,
//! and calls the page's `retex.snapshot` import, which copies the module's
//! memory: the engine, its Lua, this module's state. The pass goes on.
//!
//! A later build (an edit in the editor) starts a new instance of the
//! module with that memory and calls [`retex_resume`] instead of `_start`.
//! If what was read before the snapshot is unchanged, the pass continues
//! from `\begin{document}` with the main file's new text (and the new
//! auxiliary files, which `\begin{document}` reads next), then the driver
//! goes on as after a first pass. Otherwise the module exits with
//! [`STALE`] and the page runs the build from the start, which takes a new
//! snapshot. When the pass calls for another (new cross-references), the
//! module writes the driver's state to [`STATE_FILE`] and exits with
//! [`RERUN`]: the page resumes from the snapshot again, and the next pass
//! goes on from that state.

#![allow(unsafe_code)] // audited: see ARCHITECTURE.md

use std::cell::RefCell;
use std::io::Write;
use std::path::PathBuf;

use retex_engine::Engine;
use retex_engine::snapshot::OpenOutput;

use crate::driver::Driver;
use crate::pass::PassResult;
use crate::snapinputs::Inputs;

/// The exit code of [`retex_resume`] when the snapshot no longer fits the
/// files: the page then runs the build from the start.
pub const STALE: i32 = 75;

/// The exit code of [`retex_resume`] when another pass is needed: the page
/// resumes from the snapshot again.
pub const RERUN: i32 = 76;

/// Where a resumed pass leaves the driver's state for the next one (and
/// finds it): the page removes it when the build is over.
const STATE_FILE: &str = "/.retex-resume";

/// Writes the driver's state for the next resumed pass: the pass, the time
/// so far, what each pass wrote.
fn save_state(driver: &Driver) {
    let mut s = format!(
        "{}\n{}\n",
        driver.pass,
        driver.started.elapsed().as_secs_f64()
    );
    for written in &driver.seen {
        s.push_str("--\n");
        for (path, hash) in written {
            s.push_str(&format!("{hash}\t{}\n", path.display()));
        }
    }
    let _ = std::fs::write(STATE_FILE, s);
}

/// Restores the driver's state left by the previous resumed pass, if any.
fn load_state(driver: &mut Driver) {
    let Ok(s) = std::fs::read_to_string(STATE_FILE) else {
        return;
    };
    let mut lines = s.lines();
    let (Some(Ok(pass)), Some(Ok(secs))) = (
        lines.next().map(str::parse::<u32>),
        lines.next().map(str::parse::<f64>),
    ) else {
        return;
    };
    driver.pass = pass;
    if let Some(t) =
        std::time::Instant::now().checked_sub(std::time::Duration::from_secs_f64(secs.max(0.0)))
    {
        driver.started = t;
    }
    driver.seen.clear();
    for line in lines {
        if line == "--" {
            driver.seen.push(Vec::new());
        } else if let (Some(w), Some((hash, path))) =
            (driver.seen.last_mut(), line.split_once('\t'))
            && let Ok(hash) = hash.parse()
        {
            w.push((PathBuf::from(path), hash));
        }
    }
}

/// What a resumed pass continues with.
struct Taken {
    driver: Driver,
    engine: *mut Engine,
    format: Option<PathBuf>,
    inputs: Inputs,
    outputs: Vec<OpenOutput>,
}

thread_local! {
    /// The driver of the first pass, once `\begin{document}` has begun.
    static DRIVER: RefCell<Option<Driver>> = const { RefCell::new(None) };
    /// The engine of the pass running and its format's path.
    static PASS: RefCell<Option<(*mut Engine, Option<PathBuf>)>> = const { RefCell::new(None) };
    /// The snapshot's state, set while the page copies the memory.
    static TAKEN: RefCell<Option<Taken>> = const { RefCell::new(None) };
}

#[link(wasm_import_module = "retex")]
unsafe extern "C" {
    /// The page copies the module's memory.
    fn snapshot();
}

/// The snapshot hook for the first pass: at `\begin{document}`, asks for
/// the snapshot at the top of the main loop.
pub fn hook(driver: Driver) -> retex_engine::snapshot::Hook {
    Box::new(move |engine| {
        DRIVER.with(|d| *d.borrow_mut() = Some(driver));
        engine.loop_hook = Some(at_loop_top);
    })
}

/// A pass begins with `engine` (kept until it ends) and the format at
/// `format`.
pub fn pass_started(engine: &mut Engine, format: &Option<PathBuf>) {
    PASS.with(|p| *p.borrow_mut() = Some((engine as *mut Engine, format.clone())));
}

/// At the top of the main loop after `\begin{document}`: the snapshot.
fn at_loop_top(engine: &mut Engine) {
    if engine.total_pages > 0 {
        return;
    }
    let Some(driver) = DRIVER.with(|d| d.borrow_mut().take()) else {
        return;
    };
    let Some((ptr, format)) = PASS.with(|p| p.borrow_mut().take()) else {
        return;
    };
    let outputs = engine.snapshot_outputs();
    let inputs = Inputs::of(engine);
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    TAKEN.with(|t| {
        *t.borrow_mut() = Some(Taken {
            driver,
            engine: ptr,
            format,
            inputs,
            outputs,
        });
    });
    // SAFETY: an import of the page, without arguments.
    unsafe { snapshot() };
    // In this instance the pass goes on as usual.
    TAKEN.with(|t| t.borrow_mut().take());
}

/// No pass is resumed from a native snapshot.
pub fn is_resumed() -> bool {
    false
}

/// Never called: no pass is resumed from a native snapshot.
pub fn send_result(_result: &PassResult) -> ! {
    unreachable!("no native snapshots in the browser")
}

/// See `snapshot.rs`; unused here.
pub static ENGINE_THREAD_PROCESS: std::sync::atomic::AtomicU32 =
    std::sync::atomic::AtomicU32::new(0);

/// Called by the page, in a new instance whose memory is a snapshot's,
/// instead of `_start`: continues the snapshot's pass and the build.
/// Exits with [`STALE`] if the snapshot no longer fits the files. The
/// exit is the page's exception through this function (as through
/// `_start`), hence `C-unwind`.
///
/// A panic ends the module as it ends `_start` (the panic hook has said
/// why): with status 101, not with the panic's exception, which nothing
/// in the page catches.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn retex_resume() {
    if std::panic::catch_unwind(resume).is_err() {
        let _ = std::io::stdout().flush();
        let _ = std::io::stderr().flush();
        std::process::exit(101);
    }
}

/// [`retex_resume`]'s work; it ends with the module's exit.
fn resume() {
    let Some(t) = TAKEN.with(|t| t.borrow_mut().take()) else {
        std::process::exit(STALE);
    };
    // SAFETY: the engine of the snapshot's pass, boxed and alive when the
    // memory was copied; no other owner runs in this instance.
    let mut engine = unsafe { Box::from_raw(t.engine) };
    let debug = std::env::var_os("RETEX_DEBUG_PASSES").is_some();
    let stale = |why: String| -> ! {
        if debug {
            eprintln!("[passes] snapshot not usable: {why}");
        }
        std::process::exit(STALE);
    };
    if let Some(p) = t.inputs.changed() {
        stale(format!("{} changed", p.display()));
    }
    let reload = match engine.reloaded_inputs() {
        Ok(r) => r,
        Err(p) => stale(format!(
            "{} changed before the snapshot's point",
            p.display()
        )),
    };
    if let Err(e) = engine.resume_outputs(&t.outputs) {
        stale(format!("an output file: {e}"));
    }
    engine.reload_inputs(reload);
    let mut driver = t.driver;
    driver.started = std::time::Instant::now();
    load_state(&mut driver);
    if driver.pass > 1 {
        crate::progress::start_pass(driver.pass, "");
    }
    let args = driver.args.clone();
    let run = engine.resume_run();
    let code = match crate::pass::finish_pass(&args, engine, t.format, run) {
        Ok(result) => match driver.after_pass(result, &[]) {
            crate::driver::Next::Done(code) => code,
            // A pass to run again from the start (a pdflatex format
            // with newly downloaded hyphenation patterns): the page
            // runs the build from `_start`.
            crate::driver::Next::Restart => {
                let _ = std::io::stdout().flush();
                std::process::exit(STALE);
            }
            crate::driver::Next::Rerun => {
                save_state(&driver);
                let _ = std::io::stdout().flush();
                std::process::exit(RERUN);
            }
        },
        Err(code) => code,
    };
    let _ = std::io::stdout().flush();
    std::process::exit(i32::from(code));
}
