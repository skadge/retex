//! `--serve`: `--watch` driven by requests on stdin instead of file
//! changes, for the worker process (`retex worker`, `worker.rs`), which
//! runs one such process per project.
//!
//! A line `build` (or `build <file>`, the file that changed) on stdin
//! starts a build; `quit` or the end of stdin ends the process. The
//! first build starts when the process starts. Builds keep the preamble
//! snapshot and the page checkpoints of `--watch`.
//!
//! `SIGUSR1` cancels the running build: it sets the engine's interrupt
//! flag ([`retex_engine::INTERRUPT`]), which ends the pass at its next
//! check, and the driver runs no further pass or tool. The process that
//! holds the snapshot passes the signal on to the pass it forked; if the
//! pass has not ended two seconds later (a long computation in Lua, which
//! TeX's checks do not see), it is killed, which costs only that pass.
//! A process without a snapshot ends itself then; the worker starts a
//! new one.

#![allow(unsafe_code)] // audited: see ARCHITECTURE.md

use std::io::BufRead;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

/// Whether this process serves requests (`--serve`).
static SERVE: AtomicBool = AtomicBool::new(false);

/// The pass the snapshot's process forked and waits for, 0 if none.
static PASS_PID: AtomicI32 = AtomicI32::new(0);

/// Seconds a cancelled pass has before it is killed.
#[cfg(unix)]
const GRACE: u32 = 2;

/// Turns serving on, and the handlers of `SIGUSR1` (cancel) and `SIGALRM`
/// (the end of the grace period) on Unix.
pub fn enable() {
    SERVE.store(true, Ordering::Relaxed);
    #[cfg(unix)]
    // SAFETY: installing handlers that only touch atomics and call
    // async-signal-safe functions (kill, alarm, _exit).
    unsafe {
        libc::signal(libc::SIGUSR1, on_cancel as *const () as libc::sighandler_t);
        libc::signal(
            libc::SIGALRM,
            on_grace_over as *const () as libc::sighandler_t,
        );
    }
}

/// Whether this process serves requests.
pub fn enabled() -> bool {
    SERVE.load(Ordering::Relaxed)
}

#[cfg(unix)]
extern "C" fn on_cancel(_: libc::c_int) {
    retex_engine::INTERRUPT.store(true, Ordering::Relaxed);
    let pid = PASS_PID.load(Ordering::Relaxed);
    // SAFETY: kill(2) and alarm(2) are async-signal-safe.
    unsafe {
        if pid > 0 {
            libc::kill(pid, libc::SIGUSR1);
        }
        libc::alarm(GRACE);
    }
}

#[cfg(unix)]
extern "C" fn on_grace_over(_: libc::c_int) {
    let pid = PASS_PID.load(Ordering::Relaxed);
    // SAFETY: kill(2) and _exit(2) are async-signal-safe.
    unsafe {
        if pid > 0 {
            libc::kill(pid, libc::SIGKILL);
        } else if retex_engine::INTERRUPT.load(Ordering::Relaxed) {
            libc::_exit(130);
        }
    }
}

/// The snapshot's process forked pass `pid` and waits for it.
#[cfg_attr(not(unix), allow(dead_code))] // forks pass processes on Unix only
pub fn set_pass(pid: i32) {
    PASS_PID.store(pid, Ordering::Relaxed);
}

/// The pass ended (or this is the pass, which forwards to nobody): no
/// pass to forward a cancel to, and no grace period running.
pub fn pass_ended() {
    PASS_PID.store(0, Ordering::Relaxed);
    #[cfg(unix)]
    // SAFETY: alarm(2) cancels the pending alarm.
    unsafe {
        libc::alarm(0);
    }
}

/// A new build: the last one's cancel is over.
pub fn new_build() {
    retex_engine::INTERRUPT.store(false, Ordering::Relaxed);
    pass_ended();
}

/// Waits for the next request on stdin: `Some(file)` for a build (the
/// file that changed, empty if not given); the process ends on `quit` or
/// at the end of stdin.
pub fn wait_request() -> PathBuf {
    let stdin = std::io::stdin();
    let mut line = String::new();
    loop {
        line.clear();
        match stdin.lock().read_line(&mut line) {
            Ok(0) | Err(_) => std::process::exit(0),
            Ok(_) => {}
        }
        let l = line.trim();
        if l == "quit" {
            std::process::exit(0);
        }
        if let Some(rest) = l.strip_prefix("build") {
            new_build();
            return PathBuf::from(rest.trim());
        }
    }
}

/// Sends `SIGUSR1` to process `pid` (the worker cancelling a build of
/// its child). Returns whether it was sent.
#[cfg(unix)]
pub fn cancel(pid: u32) -> bool {
    // SAFETY: kill(2) on a child process of ours.
    unsafe { libc::kill(pid as libc::pid_t, libc::SIGUSR1) == 0 }
}

/// Without signals, a build is cancelled by ending its process.
#[cfg(not(unix))]
pub fn cancel(_pid: u32) -> bool {
    false
}
