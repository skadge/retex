//! What a pass read and wrote before a preamble snapshot (native, by
//! `fork`, in `snapshot.rs`; in the browser, a memory image, in
//! `snapshot_wasm.rs`): the snapshot is used again only while they are
//! unchanged.

use std::path::PathBuf;

use retex_engine::Engine;
use retex_engine::files::content_hash;

/// Files read (with their hash, `None` if absent) and written (with the
/// length and hash of what was written) before a snapshot.
pub(crate) struct Inputs {
    read: Vec<(PathBuf, Option<u64>)>,
    written: Vec<(PathBuf, usize, u64)>,
}

impl Inputs {
    /// What `engine` read and wrote so far, except the job's own PDF and
    /// the files being read (see [`Engine::reloaded_inputs`]).
    pub(crate) fn of(engine: &Engine) -> Inputs {
        // The job's own PDF is left out: packages may look at the previous
        // output (hyperxmp records its size as an approximate byte count),
        // and it changes with every pass.
        let own_pdf = format!(
            "{}.pdf",
            String::from_utf8_lossy(engine.job_name.as_deref().unwrap_or(b"texput"))
        );
        let open: Vec<PathBuf> = engine
            .open_input_files()
            .iter()
            .map(|p| crate::normalize(p))
            .collect();
        Inputs {
            read: engine
                .files
                .read_log
                .iter()
                .filter(|r| {
                    r.path
                        .file_name()
                        .is_none_or(|n| n.to_string_lossy() != own_pdf)
                        && !open.contains(&crate::normalize(&r.path))
                })
                .map(|r| (r.path.clone(), r.hash))
                .collect(),
            written: engine
                .written_sink
                .borrow()
                .iter()
                .map(|(p, d)| (p.clone(), d.len(), content_hash(d)))
                .collect(),
        }
    }

    /// The first input that differs on disk now, if any. In a worker's
    /// child, a project file that an overlaid file now shadows (an
    /// editor's unsaved buffer of it) differs too: a lookup of its name
    /// finds the overlaid one first.
    pub(crate) fn changed(&self) -> Option<&PathBuf> {
        let overlay = std::env::var_os(OVERLAY_VAR).map(PathBuf::from);
        for (p, h) in &self.read {
            if std::fs::read(p).ok().map(|d| content_hash(&d)) != *h {
                return Some(p);
            }
            if let Some(o) = &overlay
                && shadowed(p, o)
            {
                return Some(p);
            }
        }
        for (p, len, h) in &self.written {
            match std::fs::read(p) {
                Ok(d) if d.len() >= *len && content_hash(&d[..*len]) == *h => {}
                _ => return Some(p),
            }
        }
        None
    }
}

/// The variable that names a worker child's overlay directory (relative
/// to the current directory), set by `retex worker`.
pub(crate) const OVERLAY_VAR: &str = "RETEX_OVERLAY";

/// Whether project file `p`, read from outside `overlay`, now has an
/// overlaid file of the same name in `overlay`.
fn shadowed(p: &std::path::Path, overlay: &std::path::Path) -> bool {
    let cwd = std::env::current_dir().unwrap_or_default();
    let rel = p.strip_prefix(&cwd).unwrap_or(p);
    let rel = rel.strip_prefix(".").unwrap_or(rel);
    if rel.is_absolute() || rel.starts_with(overlay) || rel.starts_with(".retex") {
        return false;
    }
    overlay.join(rel).is_file()
}
