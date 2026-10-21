//! Running makeindex from the pass driver.
//!
//! After a pass that wrote index entries (`<job>.idx`, from makeidx's
//! `\makeindex`), makeindex makes `<job>.ind` when the entries changed, as
//! one would run it by hand between two lualatex runs. A hash of the
//! entries is kept next to the `.ind` file (`<job>.retex-idx`), so an
//! unchanged index does not rerun it.
//!
//! An `.ind` file newer than the `.idx` file was made during the pass
//! itself: imakeidx runs makeindex through the shell escape, with the
//! options the document gave, and retex leaves its result alone.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The outcome of [`update`].
pub enum Outcome {
    /// The document has no index, or it is up to date.
    Unchanged,
    /// makeindex ran and wrote a new `.ind` file at this path.
    Ran(PathBuf),
    /// makeindex failed; its output is included.
    Failed(String),
}

/// FNV-1a.
fn hash(data: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in data {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

fn modified(p: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// Runs makeindex for job `job` in `dir` if its entries changed.
pub fn update(dir: &Path, job: &str) -> Outcome {
    let idx = dir.join(format!("{job}.idx"));
    let Ok(entries) = std::fs::read(&idx) else {
        return Outcome::Unchanged;
    };
    let ind = dir.join(format!("{job}.ind"));
    if let (Some(i), Some(o)) = (modified(&idx), modified(&ind))
        && o > i
    {
        return Outcome::Unchanged;
    }
    let key = format!("{:016x}", hash(&entries));
    let state = dir.join(format!("{job}.retex-idx"));
    if ind.is_file() && std::fs::read_to_string(&state).is_ok_and(|s| s.trim() == key) {
        return Outcome::Unchanged;
    }
    crate::progress::note("running makeindex");
    if crate::report::name_tools() {
        let _hold = crate::progress::hold(false);
        eprintln!("retex: running makeindex {job}");
    }
    let out = Command::new("makeindex")
        .arg("-q")
        .arg(format!("{job}.idx"))
        .current_dir(dir)
        .output();
    match out {
        Ok(o) if o.status.success() => {
            let _ = std::fs::write(&state, format!("{key}\n"));
            Outcome::Ran(ind)
        }
        Ok(o) => {
            let _ = std::fs::remove_file(&state);
            let mut msg = String::from_utf8_lossy(&o.stdout).into_owned();
            msg.push_str(&String::from_utf8_lossy(&o.stderr));
            if let Ok(ilg) = std::fs::read(dir.join(format!("{job}.ilg"))) {
                msg.push_str(&String::from_utf8_lossy(&ilg));
            }
            Outcome::Failed(msg)
        }
        Err(e) => Outcome::Failed(format!("cannot run makeindex: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_entries_no_run() {
        let dir = std::env::temp_dir().join(format!("retex-index-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(matches!(update(&dir, "none"), Outcome::Unchanged));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
