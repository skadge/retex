//! Resuming a run from a snapshot of the process.
//!
//! The pass driver (in `retex-cli`) forks the process when LaTeX begins
//! the document: everything before is the same in every pass, so later
//! passes resume from that point instead of running the preamble again.
//! The engine's part is the hook that marks the point
//! ([`Engine::snapshot_hook`]) and the output files: they are flushed
//! before the fork, and a resumed process reopens them, cut back to their
//! length at the snapshot.

use std::io::{Seek, SeekFrom};
use std::path::PathBuf;

use crate::Engine;

/// The snapshot hook (see [`Engine::snapshot_hook`]).
pub type Hook = Box<dyn FnOnce(&mut Engine)>;

/// An output file open when the snapshot was taken.
#[derive(Clone, Debug)]
pub struct OpenOutput {
    /// The file.
    pub path: PathBuf,
    /// Its length at the snapshot.
    pub len: u64,
    /// The `\write` stream, or `None` for the log file.
    stream: Option<u32>,
}

impl Engine {
    /// Flushes all output and lists the output files that are open.
    pub fn snapshot_outputs(&mut self) -> Vec<OpenOutput> {
        self.printer.flush();
        let mut out = Vec::new();
        if self.printer.log_opened()
            && let Some(path) = &self.files.log_name
        {
            out.push(OpenOutput {
                path: path.clone(),
                len: std::fs::metadata(path).map_or(0, |m| m.len()),
                stream: None,
            });
        }
        for n in self.printer.open_write_streams() {
            if let Some(Some(path)) = self.write_paths.get(n as usize) {
                out.push(OpenOutput {
                    path: path.clone(),
                    len: std::fs::metadata(path).map_or(0, |m| m.len()),
                    stream: Some(n),
                });
            }
        }
        out
    }

    /// In a process resumed from a snapshot: reopens the output files
    /// listed by [`snapshot_outputs`](Self::snapshot_outputs), truncated to
    /// their length at the snapshot.
    pub fn resume_outputs(&mut self, outputs: &[OpenOutput]) -> std::io::Result<()> {
        for o in outputs {
            let mut f = std::fs::OpenOptions::new().write(true).open(&o.path)?;
            f.set_len(o.len)?;
            f.seek(SeekFrom::End(0))?;
            match o.stream {
                None => self
                    .printer
                    .set_log(Box::new(std::io::BufWriter::with_capacity(1 << 16, f))),
                Some(n) => {
                    let w = crate::files::RecordingWriter::resume(
                        f,
                        o.path.clone(),
                        self.written_sink.clone(),
                    );
                    self.printer.open_write(n, Box::new(w));
                }
            }
        }
        Ok(())
    }

    /// Runs the snapshot hook if `cs` is the control sequence it waits for.
    #[inline]
    pub(crate) fn check_snapshot(&mut self) {
        if self.snapshot_cs.is_some_and(|cs| cs == self.cur_cs) {
            self.snapshot_cs = None;
            if let Some(hook) = self.snapshot_hook.take() {
                hook(self);
            }
        }
    }
}
