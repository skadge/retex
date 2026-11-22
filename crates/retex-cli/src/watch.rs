//! `--watch`: rebuild the document when one of its input files changes.
//!
//! After a build, the driver records the modification time and size of
//! every file the last pass read (and of the images it included), then
//! polls them. With a preamble snapshot (see [`crate::snapshot`]) the
//! process holding the snapshot rebuilds from it, so an edit of the
//! document body costs no preamble at all; an edit of the preamble
//! restarts the program, and so does Enter on the terminal (a full
//! rebuild).

#![allow(unsafe_code)] // audited: see ARCHITECTURE.md

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// How often files are checked.
const POLL: Duration = Duration::from_millis(200);
/// How long to wait after a change before rebuilding, so that an editor
/// can finish saving.
const SETTLE: Duration = Duration::from_millis(100);

/// The modification time and size of files (`None`: the file is absent).
pub struct Stamps(HashMap<PathBuf, Option<(SystemTime, u64)>>);

fn stamp(p: &Path) -> Option<(SystemTime, u64)> {
    let m = std::fs::metadata(p).ok()?;
    Some((m.modified().ok()?, m.len()))
}

impl Stamps {
    /// The current stamps of `paths`.
    pub fn of(paths: &[PathBuf]) -> Stamps {
        Stamps(paths.iter().map(|p| (p.clone(), stamp(p))).collect())
    }

    /// The first file whose stamp differs now, if any.
    fn changed(&self) -> Option<&PathBuf> {
        self.0.iter().find(|(p, s)| stamp(p) != **s).map(|(p, _)| p)
    }
}

/// What ends the wait for a change.
pub enum Event {
    /// This file changed (relative to the current directory if it is
    /// under it).
    Changed(PathBuf),
    /// Enter was pressed: a full rebuild.
    Enter,
}

/// Waits until one of the files changes, or Enter is pressed on the
/// terminal.
pub fn wait(stamps: &Stamps) -> Event {
    // A worker's child process: builds are requested.
    if crate::serve::enabled() {
        return Event::Changed(crate::serve::wait_request());
    }
    if crate::report::config().verbose {
        eprintln!("retex: watching {} files for changes", stamps.0.len());
    }
    loop {
        std::thread::sleep(POLL);
        if enter_pressed() {
            return Event::Enter;
        }
        if let Some(p) = stamps.changed() {
            std::thread::sleep(SETTLE);
            let cwd = std::env::current_dir().unwrap_or_default();
            return Event::Changed(p.strip_prefix(&cwd).unwrap_or(p).to_path_buf());
        }
    }
}

/// Whether a line was typed on the terminal (stdin) since the last look,
/// which is then read. No thread waits on the terminal: the process forks
/// for its passes, which needs it to have one thread.
#[cfg(unix)]
fn enter_pressed() -> bool {
    use std::io::IsTerminal;
    if !std::io::stdin().is_terminal() {
        return false;
    }
    let mut fds = libc::pollfd {
        fd: libc::STDIN_FILENO,
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: polls one descriptor described by a structure of this
    // frame, without waiting.
    let ready = unsafe { libc::poll(&mut fds, 1, 0) } > 0 && fds.revents & libc::POLLIN != 0;
    if ready {
        let mut line = String::new();
        let _ = std::io::stdin().read_line(&mut line);
    }
    ready
}

#[cfg(not(unix))]
fn enter_pressed() -> bool {
    false
}

/// The variable through which a restarted program (see [`restart`])
/// learns the file whose change restarted it.
pub const CHANGED_VAR: &str = "RETEX_WATCH_CHANGED";

/// Starts the program again with the same arguments (the preamble
/// changed, so the snapshot cannot be used).
#[cfg(unix)]
pub fn restart(changed: Option<&Path>) -> ! {
    use std::os::unix::process::CommandExt;
    let err = match std::env::current_exe() {
        Ok(exe) => std::process::Command::new(exe)
            .args(std::env::args_os().skip(1))
            .env(CHANGED_VAR, changed.unwrap_or(Path::new("")))
            // The answer to the download question holds for the session.
            .envs(crate::texlive::answer_env())
            .exec(),
        Err(e) => e,
    };
    eprintln!("retex: cannot restart: {err}");
    std::process::exit(1)
}
