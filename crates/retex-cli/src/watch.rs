//! `--watch`: rebuild the document when one of its input files changes.
//!
//! After a build, the driver records the modification time and size of
//! every file the last pass read (and of the images it included), then
//! polls them. With a preamble snapshot (see [`crate::snapshot`]) the
//! process holding the snapshot rebuilds from it, so an edit of the
//! document body costs no preamble at all; an edit of the preamble
//! restarts the program.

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

/// Waits until one of the files changes; returns it.
pub fn wait(stamps: &Stamps) -> PathBuf {
    eprintln!(
        "retex: watching {} files for changes (Ctrl-C to stop)",
        stamps.0.len()
    );
    loop {
        std::thread::sleep(POLL);
        if let Some(p) = stamps.changed() {
            std::thread::sleep(SETTLE);
            eprintln!("retex: {} changed; rebuilding", p.display());
            return p.clone();
        }
    }
}

/// Starts the program again with the same arguments (the preamble
/// changed, so the snapshot cannot be used).
#[cfg(unix)]
pub fn restart() -> ! {
    use std::os::unix::process::CommandExt;
    let err = match std::env::current_exe() {
        Ok(exe) => std::process::Command::new(exe)
            .args(std::env::args_os().skip(1))
            .exec(),
        Err(e) => e,
    };
    eprintln!("retex: cannot restart: {err}");
    std::process::exit(1)
}
