//! The transcript (`.ilg` file) and the terminal output.
//!
//! makeindex reports its progress on both: a line per phase, with a dot
//! for each thousand entries (the first dot at the first entry); errors
//! and warnings go to the transcript only, on lines of their own. A
//! message starts on a new line if an entry was accepted or written (or a
//! style parameter set) since the last message, whether or not that
//! printed a dot, and the first message does (observed: an error after
//! accepted entries is preceded by an empty line when the previous error
//! ended the line; the phase lines do not count).

use crate::{Diagnostic, Severity};

/// The transcript and the terminal.
#[derive(Default)]
pub struct Log {
    /// The `.ilg` file.
    pub ilg: Vec<u8>,
    /// What goes to the terminal (standard error), unless quiet.
    pub term: Vec<u8>,
    /// Whether the terminal output is suppressed (`-q`).
    pub quiet: bool,
    /// Whether the next message starts with a line end.
    need_nl: bool,
    /// The diagnostics, as they are reported.
    pub diagnostics: Vec<Diagnostic>,
}

impl Log {
    /// A new log.
    pub fn new(quiet: bool) -> Self {
        // Observed: a first message starts on a new line.
        Log {
            quiet,
            need_nl: true,
            ..Default::default()
        }
    }

    /// Writes to the transcript and the terminal.
    pub fn both(&mut self, s: &[u8]) {
        self.ilg.extend_from_slice(s);
        if !self.quiet {
            self.term.extend_from_slice(s);
        }
    }

    /// Something was written on the current line.
    pub fn set_nl(&mut self) {
        self.need_nl = true;
    }

    /// The current line was ended.
    pub fn clear_nl(&mut self) {
        self.need_nl = false;
    }

    /// Counts an entry (accepted, or written): the first of each thousand
    /// prints a dot.
    pub fn tick(&mut self, count: usize) {
        if count % 1000 == 1 {
            self.both(b".");
        }
        self.need_nl = true;
    }

    /// Writes an error or warning message to the transcript, on a line of
    /// its own.
    pub fn error_block(&mut self, s: &[u8]) {
        if self.need_nl {
            self.ilg.push(b'\n');
        }
        self.ilg.extend_from_slice(s);
        self.need_nl = false;
    }

    /// Records a diagnostic.
    pub fn diagnostic(&mut self, severity: Severity, message: String, file: &str, line: u32) {
        self.diagnostics.push(Diagnostic {
            severity,
            message,
            file: Some(file.to_owned()),
            line: Some(line),
        });
    }
}
