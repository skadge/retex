//! The figure cache (`docs/design/figure-cache.md`), step 1: recording
//! what each `tikzpicture` read from a file would need to be cached (its
//! key, its global assignments), what stops it from being cached, and the
//! time it takes. `RETEX_FIGURES=stats` prints the statistics at the end
//! of the run.

use std::time::Instant;

use crate::Engine;
use crate::eqtb::Loc;
use crate::fingerprint::Fp;
use crate::hash::CsId;
use crate::input::{Level, LineSource};

/// The recorder's state.
#[derive(Default)]
pub struct Figures {
    /// `\tikzpicture` (the macro `\begin{tikzpicture}` calls), when
    /// recording.
    pub cs: Option<CsId>,
    /// The picture being recorded.
    active: Option<Recording>,
    /// The pictures recorded.
    pub pictures: Vec<Picture>,
}

/// A picture being recorded.
struct Recording {
    /// The group level of its environment: it ends when the group does.
    level: u16,
    started: Instant,
    file: String,
    line: i32,
    /// The hash of its source text, if read from a file.
    source: Option<u64>,
    globals: Vec<Loc>,
    reasons: Vec<&'static str>,
}

/// A picture recorded.
pub struct Picture {
    /// The file of its `\begin{tikzpicture}`.
    pub file: String,
    /// The line of its `\begin{tikzpicture}`.
    pub line: i32,
    /// Microseconds from its start to the end of its group.
    pub us: u64,
    /// The hash of its source text, if read from a file.
    pub source: Option<u64>,
    /// The number of global assignments it made.
    pub globals: usize,
    /// Why it could not be cached (empty: it could).
    pub reasons: Vec<&'static str>,
}

impl Figures {
    /// Whether a picture is being recorded.
    #[inline]
    pub fn recording(&self) -> bool {
        self.active.is_some()
    }

    /// Notes something that stops the picture being recorded from being
    /// cached.
    #[inline]
    pub fn taint(&mut self, why: &'static str) {
        if let Some(r) = &mut self.active
            && !r.reasons.contains(&why)
        {
            r.reasons.push(why);
        }
    }

    /// Notes a global assignment.
    #[inline]
    pub fn global(&mut self, loc: Loc) {
        if let Some(r) = &mut self.active {
            r.globals.push(loc);
        }
    }

    /// The statistics, as lines for the terminal.
    pub fn summary(&self) -> String {
        let n = self.pictures.len();
        let ok: Vec<&Picture> = self
            .pictures
            .iter()
            .filter(|p| p.reasons.is_empty())
            .collect();
        let total: u64 = self.pictures.iter().map(|p| p.us).sum();
        let cached: u64 = ok.iter().map(|p| p.us).sum();
        let mut out = format!(
            "[figures] {n} pictures, {:.3} s; {} cacheable, {:.3} s\n",
            total as f64 / 1e6,
            ok.len(),
            cached as f64 / 1e6
        );
        let mut reasons: Vec<(&str, usize)> = Vec::new();
        for p in &self.pictures {
            for r in &p.reasons {
                match reasons.iter_mut().find(|(k, _)| k == r) {
                    Some((_, c)) => *c += 1,
                    None => reasons.push((r, 1)),
                }
            }
        }
        reasons.sort_by(|a, b| b.1.cmp(&a.1));
        for (r, c) in reasons {
            out.push_str(&format!("[figures]   {c} {r}\n"));
        }
        out
    }
}

/// The text after position `loc` of the line `buf` and the rest of the
/// file `data` from `pos`, up to the `\end{tikzpicture}` matching the
/// picture just begun (comments skipped, nested pictures counted); `None`
/// without one.
fn picture_source(buf: &[u32], loc: usize, data: &[u8], pos: usize) -> Option<Vec<u8>> {
    let mut text: Vec<u8> = Vec::new();
    for &c in &buf[loc.min(buf.len())..] {
        if let Some(ch) = char::from_u32(c) {
            let mut b = [0; 4];
            text.extend_from_slice(ch.encode_utf8(&mut b).as_bytes());
        }
    }
    text.push(b'\n');
    text.extend_from_slice(&data[pos.min(data.len())..]);
    let (begin, end): (&[u8], &[u8]) = (b"\\begin{tikzpicture}", b"\\end{tikzpicture}");
    let mut depth = 1;
    let mut i = 0;
    while i < text.len() {
        match text[i] {
            b'\\' if text[i..].starts_with(end) => {
                depth -= 1;
                if depth == 0 {
                    text.truncate(i + end.len());
                    return Some(text);
                }
                i += end.len();
            }
            b'\\' if text[i..].starts_with(begin) => {
                depth += 1;
                i += begin.len();
            }
            // A control symbol: `\%` is no comment.
            b'\\' => i += 2,
            b'%' => {
                while i < text.len() && text[i] != b'\n' {
                    i += 1;
                }
            }
            _ => i += 1,
        }
    }
    None
}

/// Lua functions (`\luafunction`, `\luadef`) whose results depend on
/// their arguments only: expl3's.
const PURE_LUA_FUNCTIONS: &[&[u8]] = &[b"__str_if_eq:nn", b"__kernel_str_mdfive_hash:n"];

impl Engine {
    /// Before callback `name` runs: while recording, notes Lua code of a
    /// package's own.
    #[inline]
    pub(crate) fn figure_callback(&mut self, name: &str) {
        if self.figures.recording()
            && let Some(h) = self.lua.clone()
            && h.foreign_callback(name)
        {
            self.figures.taint("Lua callbacks");
        }
    }

    /// Before Lua function `cs` runs: while recording, notes it unless it
    /// is pure.
    #[inline]
    pub(crate) fn figure_lua_function(&mut self) {
        if self.figures.recording() && !PURE_LUA_FUNCTIONS.contains(&self.hash.name(self.cur_cs)) {
            self.figures.taint("Lua code");
        }
    }

    /// Whether `\write` stream `stream` goes to a file.
    pub(crate) fn write_file_open(&self, stream: i32) -> bool {
        (0..=127).contains(&stream) && self.printer.write_open(stream as u32)
    }

    /// At a macro call: starts recording if it is `\tikzpicture`.
    #[inline]
    pub(crate) fn check_figure(&mut self) {
        if self.figures.cs == Some(self.cur_cs) && !self.figures.recording() {
            self.start_figure();
        }
    }

    fn start_figure(&mut self) {
        // The picture's source: the file being read, right after
        // `\begin{tikzpicture}`.
        let mut source = None;
        let mut file = String::new();
        let mut line = 0;
        if let Some(Level::Text(t)) = self
            .input
            .stack
            .iter()
            .rev()
            .find(|l| matches!(l, Level::Text(t) if t.is_input_file))
        {
            file = String::from_utf8_lossy(&t.name).into_owned();
            line = t.line;
            let before: String = t.buf[..t.loc.min(t.buf.len())]
                .iter()
                .filter_map(|&c| char::from_u32(c))
                .collect();
            if before.trim_end().ends_with("\\begin{tikzpicture}")
                && let LineSource::File { data, pos } = &t.source
                && let Some(text) = picture_source(&t.buf, t.loc, data, *pos)
            {
                let mut fp = Fp::default();
                fp.bytes(&text);
                source = Some(fp.get());
            }
        }
        let mut reasons = Vec::new();
        if source.is_none() {
            reasons.push("not read from a file");
        }
        self.figures.active = Some(Recording {
            level: self.save.cur_level,
            started: Instant::now(),
            file,
            line,
            source,
            globals: Vec::new(),
            reasons,
        });
    }

    /// After a group ends (with `aftergroup`: tokens were saved for after
    /// it): ends the recording if it was the picture's.
    pub(crate) fn check_figure_end(&mut self, aftergroup: bool) {
        let Some(r) = &self.figures.active else {
            return;
        };
        if self.save.cur_level >= r.level {
            return;
        }
        if aftergroup {
            self.figures.taint("\\aftergroup at its end");
        }
        let r = self.figures.active.take().expect("a recording");
        self.figures.pictures.push(Picture {
            file: r.file,
            line: r.line,
            us: r.started.elapsed().as_micros() as u64,
            source: r.source,
            globals: r.globals.len(),
            reasons: r.reasons,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chars(s: &str) -> Vec<u32> {
        s.chars().map(u32::from).collect()
    }

    #[test]
    fn source_up_to_the_matching_end() {
        let buf = chars("\\begin{tikzpicture}[x=1cm] % \\end{tikzpicture}\n");
        let data =
            b"\\draw (0,0);\n\\begin{tikzpicture}\\end{tikzpicture}\n\\end{tikzpicture} after\n";
        let text = picture_source(&buf, 19, data, 0).unwrap();
        assert_eq!(
            String::from_utf8(text).unwrap(),
            "[x=1cm] % \\end{tikzpicture}\n\n\\draw (0,0);\n\\begin{tikzpicture}\\end{tikzpicture}\n\\end{tikzpicture}"
        );
        assert!(picture_source(&buf, 19, b"\\draw;\n", 0).is_none());
    }
}
