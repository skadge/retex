//! Fragments: pieces of TeX source (a formula, a paragraph) typeset each
//! on a page of its own, as tight as its box, with the `preview` package.
//!
//! [`Batch::new`] makes the LaTeX document of a preamble and a list of
//! [`Fragment`]s. The host writes it under [`Batch::file_name`], builds
//! it with retex (one pass is enough), and gives [`Batch::results`] the
//! build's log, its number of pages and the place of each diagnostic.
//! The results are, per fragment, its page, the dimensions of its box,
//! and its diagnostics with their lines counted from the fragment's
//! first line.
//!
//! The crate does no I/O and depends on nothing; it builds for
//! `wasm32-unknown-unknown`. `retex::Worker::fragments` uses it, and so
//! can a host that builds the document with retex's WebAssembly module.
//!
//! The metrics of each box come from a line the document writes to the
//! log (`\immediate\write-1`), with the height, depth and width of the
//! box in sp. Each fragment is boxed (`\setbox0=\hbox{...}`) and then put
//! in a `preview` environment, so that its group closes before the next
//! fragment starts.
//!
//! ```
//! use retex_fragments::{Batch, DiagnosticRef, Fragment, FragmentMode};
//!
//! let batch = Batch::new(
//!     "\\documentclass{article}\n\\usepackage{amsmath}",
//!     &[Fragment { id: 7, source: "x^2".into(), mode: FragmentMode::InlineMath }],
//! );
//! // The host writes batch.text() under batch.file_name() and builds it;
//! // here, the log and diagnostics of such a build.
//! let log = "retex-fragment:0:533465:0:668467\n";
//! let first = *batch.lines(0).unwrap().start();
//! let diagnostics = [DiagnosticRef::new(Some(batch.file_name()), Some(first), false)];
//! let results = batch.results(log, 1, &diagnostics);
//! assert_eq!(results[0].id, 7);
//! assert_eq!(results[0].page, Some(0));
//! assert!((results[0].height_pt - 8.14).abs() < 0.01);
//! assert_eq!(results[0].diagnostics[0].line, 1);
//! ```

use std::ops::RangeInclusive;

/// How a [`Fragment`] is typeset.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum FragmentMode {
    /// Math in text style (`$...$`).
    InlineMath,
    /// Math in display style (`$\displaystyle ...$`): one formula, or
    /// several lines with amsmath's `aligned` or `gathered`.
    DisplayMath,
    /// Text in a paragraph `width_pt` wide (a `minipage`).
    Text {
        /// The width of the paragraph, in TeX points.
        width_pt: f32,
    },
}

/// A piece of TeX source typeset on a page of its own.
#[derive(Clone, Debug)]
pub struct Fragment {
    /// The host's number for the fragment, returned in its result.
    pub id: u64,
    /// The source: the math without its delimiters, or the text.
    pub source: String,
    /// How it is typeset.
    pub mode: FragmentMode,
}

/// The message of a fragment that is not typeset because its braces are
/// unbalanced.
pub const UNBALANCED: &str = "unbalanced braces in the fragment: not typeset";

/// The marker of the metrics lines in the log.
const METRICS: &str = "retex-fragment:";

/// The document of a list of fragments after a preamble.
#[derive(Clone, Debug)]
pub struct Batch {
    text: String,
    file_name: String,
    ids: Vec<u64>,
    /// The lines of each fragment's source in the document, from 1.
    ranges: Vec<(u32, u32)>,
    /// Whether each fragment was left out (unbalanced braces).
    refused: Vec<bool>,
}

/// What [`Batch::results`] needs of a diagnostic of the build: its file
/// and line, as retex reports them (the `file` and `line` of a
/// `diagnostic` record of `--message-format=json`), and whether it is an
/// error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct DiagnosticRef<'a> {
    /// The file, as retex names it (relative or absolute).
    pub file: Option<&'a str>,
    /// The line, from 1.
    pub line: Option<u32>,
    /// Whether it is an error (severity `error`).
    pub error: bool,
}

impl<'a> DiagnosticRef<'a> {
    /// The place of a diagnostic and whether it is an error.
    pub fn new(file: Option<&'a str>, line: Option<u32>, error: bool) -> DiagnosticRef<'a> {
        DiagnosticRef { file, line, error }
    }
}

/// A diagnostic of a fragment: which of the diagnostics given to
/// [`Batch::results`] it is, and its line in the fragment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct FragmentDiagnostic {
    /// Its index in the diagnostics given to [`Batch::results`].
    pub index: usize,
    /// Its line, counted from the fragment's first line (from 1).
    pub line: u32,
}

/// The result of one [`Fragment`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct FragmentResult {
    /// The fragment's [`Fragment::id`].
    pub id: u64,
    /// The fragment's page in the document, from 0; `None` when it has
    /// errors (a page may still be there) or was not typeset.
    pub page: Option<u32>,
    /// The width of its box, in TeX points (the page's width).
    pub width_pt: f32,
    /// The height of its box above the baseline.
    pub height_pt: f32,
    /// The depth of its box below the baseline (the page's height is
    /// height plus depth).
    pub depth_pt: f32,
    /// Why it was not typeset ([`UNBALANCED`]), an error of its own that
    /// is not among the build's diagnostics.
    pub refused: Option<&'static str>,
    /// Its diagnostics among those of the build, in their order.
    pub diagnostics: Vec<FragmentDiagnostic>,
}

impl Batch {
    /// The document of `fragments` after `preamble`, the part of a
    /// document before `\begin{document}` (`\documentclass{article}` is
    /// added when it has none). A fragment with unbalanced braces is left
    /// out (its page is empty), as it would change the fragments after
    /// it.
    pub fn new(preamble: &str, fragments: &[Fragment]) -> Batch {
        let mut s = String::new();
        if !preamble.contains("\\documentclass") {
            s.push_str("\\documentclass{article}\n");
        }
        s.push_str(preamble.trim_end());
        s.push_str(
            "\n\\usepackage[active,tightpage]{preview}\n\\setlength\\PreviewBorder{0pt}\n\
             \\begin{document}\n",
        );
        let mut lines = s.lines().count() as u32;
        let mut ranges = Vec::new();
        let mut refused = Vec::new();
        for (i, f) in fragments.iter().enumerate() {
            let (open, close) = match f.mode {
                FragmentMode::InlineMath => ("\\setbox0=\\hbox{$".to_owned(), "$}"),
                FragmentMode::DisplayMath => ("\\setbox0=\\hbox{$\\displaystyle".to_owned(), "$}"),
                FragmentMode::Text { width_pt } => (
                    format!("\\setbox0=\\hbox{{\\begin{{minipage}}{{{width_pt}pt}}"),
                    "\\end{minipage}}",
                ),
            };
            let balanced = braces_balanced(&f.source);
            refused.push(!balanced);
            let source = if balanced { f.source.as_str() } else { "" };
            let source = source.trim_end_matches('\n');
            s.push_str(&open);
            s.push('\n');
            lines += 1;
            let first = lines + 1;
            s.push_str(source);
            s.push('\n');
            lines += source.lines().count().max(1) as u32;
            ranges.push((first, lines));
            s.push_str(close);
            s.push_str(&format!(
                "\n\\immediate\\write-1{{{METRICS}{i}:\\number\\ht0:\\number\\dp0:\\number\\wd0}}%\n\
                 \\begin{{preview}}\\box0\\end{{preview}}\n"
            ));
            lines += 3;
        }
        s.push_str("\\end{document}\n");
        Batch {
            text: s,
            file_name: format!("{:016x}.tex", fnv(preamble.as_bytes())),
            ids: fragments.iter().map(|f| f.id).collect(),
            ranges,
            refused,
        }
    }

    /// The document's text.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The name to write the document under: 16 hexadecimal digits, a
    /// hash of the preamble, and `.tex`. The same preamble gives the same
    /// name, so the job name (and with it the preamble snapshot of a
    /// worker) stays from one batch to the next.
    pub fn file_name(&self) -> &str {
        &self.file_name
    }

    /// The number of fragments.
    pub fn len(&self) -> usize {
        self.ids.len()
    }

    /// Whether the batch has no fragment.
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// The lines of fragment `i`'s source in the document, from 1 (one
    /// line for an empty fragment).
    pub fn lines(&self, i: usize) -> Option<RangeInclusive<u32>> {
        self.ranges.get(i).map(|&(a, b)| a..=b)
    }

    /// The fragment a place of the document is in, and the line in that
    /// fragment (from 1): `None` for a place in another file, in the
    /// preamble, or between fragments. `file` is matched by its end, so
    /// that a path with directories (`.retex/fragments/<name>`) or an
    /// absolute one also matches.
    pub fn locate(&self, file: Option<&str>, line: Option<u32>) -> Option<(usize, u32)> {
        let file = file?;
        let line = line?;
        let ours = file == self.file_name
            || file
                .strip_suffix(self.file_name.as_str())
                .is_some_and(|dir| dir.ends_with('/') || dir.ends_with('\\'));
        if !ours {
            return None;
        }
        let i = self
            .ranges
            .iter()
            .position(|&(a, b)| line >= a && line <= b)?;
        Some((i, line - self.ranges[i].0 + 1))
    }

    /// The results of the fragments, in their order, from the build of
    /// the document: its `log` (the text of the log file), the number of
    /// `pages` of its PDF (the `pages` of the `finished` record, 0 when
    /// there is no PDF), and its `diagnostics`.
    ///
    /// A fragment has a page when its metrics are in the log, it has no
    /// error, and the PDF has that page. An error in a fragment leaves
    /// the others unchanged, except an error that ends the build
    /// (`\end{document}` in a fragment, say): the fragments after it have
    /// no page.
    pub fn results(
        &self,
        log: &str,
        pages: u32,
        diagnostics: &[DiagnosticRef<'_>],
    ) -> Vec<FragmentResult> {
        let metrics = metrics(log);
        let mut own: Vec<Vec<FragmentDiagnostic>> = vec![Vec::new(); self.len()];
        let mut errors = vec![false; self.len()];
        for (index, d) in diagnostics.iter().enumerate() {
            if let Some((i, line)) = self.locate(d.file, d.line) {
                own[i].push(FragmentDiagnostic { index, line });
                errors[i] |= d.error;
            }
        }
        let pt = |sp: i64| sp as f32 / 65536.0;
        own.into_iter()
            .enumerate()
            .map(|(i, diagnostics)| {
                let m = metrics.get(i).copied();
                let refused = self.refused[i].then_some(UNBALANCED);
                let failed = errors[i] || refused.is_some();
                let (h, d, w) = m.unwrap_or((0, 0, 0));
                let page = i as u32;
                FragmentResult {
                    id: self.ids[i],
                    page: (m.is_some() && !failed && page < pages).then_some(page),
                    width_pt: pt(w),
                    height_pt: pt(h),
                    depth_pt: pt(d),
                    refused,
                    diagnostics,
                }
            })
            .collect()
    }
}

/// Whether the braces of `source` are balanced, outside comments and
/// without `\{` and `\}`.
pub fn braces_balanced(source: &str) -> bool {
    let mut depth: i64 = 0;
    for line in source.lines() {
        let mut chars = line.chars();
        while let Some(c) = chars.next() {
            match c {
                '\\' => {
                    chars.next();
                }
                '%' => break,
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth < 0 {
                        return false;
                    }
                }
                _ => {}
            }
        }
    }
    depth == 0
}

/// The height, depth and width (in sp) of each fragment, by index, from
/// the metrics lines of `log`, up to the first fragment without one.
fn metrics(log: &str) -> Vec<(i64, i64, i64)> {
    let mut out: Vec<(usize, (i64, i64, i64))> = log
        .lines()
        .filter_map(|l| {
            let rest = l.strip_prefix(METRICS)?;
            let mut it = rest.split(':').map(|v| v.trim().parse::<i64>().ok());
            let i = usize::try_from(it.next()??).ok()?;
            Some((i, (it.next()??, it.next()??, it.next()??)))
        })
        .collect();
    out.sort_by_key(|(i, _)| *i);
    let mut v = Vec::new();
    for (i, m) in out {
        if i == v.len() {
            v.push(m);
        }
    }
    v
}

/// FNV-1a, for the name of a preamble's document.
fn fnv(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(id: u64, source: &str, mode: FragmentMode) -> Fragment {
        Fragment {
            id,
            source: source.to_owned(),
            mode,
        }
    }

    #[test]
    fn braces() {
        assert!(braces_balanced("\\frac{a}{b} \\{ % }"));
        assert!(braces_balanced(""));
        assert!(!braces_balanced("\\frac{a}{b"));
        assert!(!braces_balanced("}{"));
        assert!(!braces_balanced("a}"));
        assert!(braces_balanced("{a\n}"));
    }

    #[test]
    fn generation() {
        let b = Batch::new(
            "\\usepackage{amsmath}\n\n",
            &[
                f(1, "x^2", FragmentMode::InlineMath),
                f(2, "\\int f", FragmentMode::DisplayMath),
                f(3, "Text.", FragmentMode::Text { width_pt: 100.5 }),
            ],
        );
        let t = b.text();
        assert!(t.starts_with("\\documentclass{article}\n\\usepackage{amsmath}\n"));
        assert!(t.contains("\\usepackage[active,tightpage]{preview}\n"));
        assert!(t.contains("\\setbox0=\\hbox{$\n"));
        assert!(t.contains("\\setbox0=\\hbox{$\\displaystyle\n"));
        assert!(t.contains("\\begin{minipage}{100.5pt}\nText.\n\\end{minipage}}\n"));
        assert!(t.contains("\\immediate\\write-1{retex-fragment:2:\\number\\ht0:"));
        assert_eq!(t.matches("\\begin{preview}\\box0\\end{preview}").count(), 3);
        assert!(t.ends_with("\\end{document}\n"));
        assert_eq!(b.len(), 3);
        // A class of its own is kept.
        let c = Batch::new("\\documentclass[12pt]{report}", &[]);
        assert!(c.text().starts_with("\\documentclass[12pt]{report}\n"));
        assert!(c.is_empty());
        // The name depends on the preamble only.
        assert_eq!(
            c.file_name(),
            Batch::new(
                "\\documentclass[12pt]{report}",
                &[f(1, "x", FragmentMode::InlineMath)]
            )
            .file_name()
        );
        assert_ne!(c.file_name(), b.file_name());
        assert_eq!(c.file_name().len(), 20);
        assert!(c.file_name().ends_with(".tex"));
    }

    #[test]
    fn line_ranges() {
        let b = Batch::new(
            "\\usepackage{amsmath}",
            &[
                f(1, "a\nb\n", FragmentMode::InlineMath),
                f(2, "{", FragmentMode::InlineMath),
                f(3, "", FragmentMode::DisplayMath),
                f(4, "c\n\nd", FragmentMode::Text { width_pt: 50.0 }),
            ],
        );
        let lines: Vec<&str> = b.text().lines().collect();
        let at = |n: u32| lines[n as usize - 1];
        let r = b.lines(0).unwrap();
        assert_eq!((at(*r.start()), at(*r.end())), ("a", "b"));
        // Left out: one empty line, as for an empty fragment.
        assert_eq!(b.lines(1).map(|r| r.count()), Some(1));
        assert_eq!(at(*b.lines(1).unwrap().start()), "");
        assert_eq!(b.lines(2).map(|r| r.count()), Some(1));
        let r = b.lines(3).unwrap();
        assert_eq!((at(*r.start()), at(*r.end())), ("c", "d"));
        assert_eq!(r.count(), 3);
        assert_eq!(b.lines(4), None);
        // Places in the document, by file and line.
        let name = b.file_name().to_owned();
        let first = *b.lines(3).unwrap().start();
        assert_eq!(b.locate(Some(&name), Some(first + 2)), Some((3, 3)));
        let path = format!("/work/.retex/fragments/{name}");
        assert_eq!(b.locate(Some(&path), Some(first)), Some((3, 1)));
        assert_eq!(b.locate(Some(&format!("x{name}")), Some(first)), None);
        assert_eq!(b.locate(Some("other.tex"), Some(first)), None);
        assert_eq!(b.locate(Some(&name), Some(1)), None);
        assert_eq!(b.locate(Some(&name), None), None);
        assert_eq!(b.locate(None, Some(first)), None);
    }

    #[test]
    fn metrics_parsing() {
        let log = "x\nretex-fragment:1:5:0:7\nretex-fragment:0:10:2:30\n\
                   retex-fragment:3:1:1:1\nretex-fragment:bad\nretex-fragment:2:1:x:1\n";
        // The fourth one has no metrics before it: it ends the list.
        assert_eq!(metrics(log), [(10, 2, 30), (5, 0, 7)]);
        assert_eq!(metrics(""), []);
        assert_eq!(metrics("retex-fragment:0:-3:4:65536\n"), [(-3, 4, 65536)]);
    }

    #[test]
    fn results() {
        let b = Batch::new(
            "",
            &[
                f(10, "x", FragmentMode::InlineMath),
                f(11, "a\n\\undefined", FragmentMode::InlineMath),
                f(12, "}{", FragmentMode::InlineMath),
                f(13, "y", FragmentMode::InlineMath),
                f(14, "z", FragmentMode::InlineMath),
            ],
        );
        let name = b.file_name().to_owned();
        let second = *b.lines(1).unwrap().start();
        let fourth = *b.lines(3).unwrap().start();
        let log = "retex-fragment:0:65536:0:131072\nretex-fragment:1:0:0:0\n\
                   retex-fragment:2:0:0:0\nretex-fragment:3:1:2:3\n";
        let diagnostics = [
            DiagnosticRef::new(Some("article.cls"), Some(2), true),
            DiagnosticRef::new(Some(&name), Some(second + 1), true),
            DiagnosticRef::new(Some(&name), Some(fourth), false),
            DiagnosticRef::new(None, None, false),
        ];
        let r = b.results(log, 5, &diagnostics);
        assert_eq!(r.len(), 5);
        assert_eq!(
            r.iter().map(|r| r.id).collect::<Vec<_>>(),
            [10, 11, 12, 13, 14]
        );
        assert_eq!(r[0].page, Some(0));
        assert_eq!(
            (r[0].height_pt, r[0].depth_pt, r[0].width_pt),
            (1.0, 0.0, 2.0)
        );
        assert!(r[0].diagnostics.is_empty());
        assert_eq!(r[1].page, None);
        assert_eq!(r[1].diagnostics, [FragmentDiagnostic { index: 1, line: 2 }]);
        assert_eq!(r[2].page, None);
        assert_eq!(r[2].refused, Some(UNBALANCED));
        // A warning leaves the page.
        assert_eq!(r[3].page, Some(3));
        assert_eq!(r[3].diagnostics, [FragmentDiagnostic { index: 2, line: 1 }]);
        // No metrics (the build ended before it): no page.
        assert_eq!(r[4].page, None);
        // A PDF with fewer pages.
        assert_eq!(b.results(log, 3, &[])[3].page, None);
    }
}
