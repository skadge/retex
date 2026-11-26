//! A part of [retex](https://docs.rs/retex) without a stable API: its
//! items may change in any release. Programs use the
//! [`retex`](https://docs.rs/retex) crate.
//!
//! Index processing for retex: makeindex.
//!
//! makeindex reads the entries LaTeX writes to an `.idx` file
//! (`\indexentry{key}{page}`, from `\index`), sorts them, merges their
//! page numbers into lists and ranges, and writes the `.ind` file that
//! `\printindex` reads, in a format an `.ist` style file can change. The
//! same program makes doc's change history (`.glo` to `.gls`, with
//! `gglo.ist`) and other lists of that kind.
//!
//! The target is makeindex 2.17 as TeX Live ships it: the same `.ind`
//! file byte for byte, and the same messages in the transcript (`.ilg`
//! file). It runs in process: inputs are read through [`FileAccess`], so
//! that it also works where no external program can be started (the
//! browser, WASI). Outputs are returned in an [`Output`]; the caller
//! writes them. [`Invocation`] parses a makeindex command line (for the
//! commands documents run through the shell escape).
//!
//! The differential test harness (`cargo xtask index`, see
//! `docs/manual/chapters/testing.tex`) compares it with the installed `makeindex` through
//! the `makeindex` example.

mod cli;
mod files;
mod log;
mod page;
mod scan;
mod sort;
mod style;
mod write;

pub use cli::Invocation;
pub use files::{DirFiles, FileAccess, FileKind, MemFiles};

/// The banner, first line of the transcript.
const BANNER: &str = concat!(
    "This is makeindex, version 2.17 [retex ",
    env!("CARGO_PKG_VERSION"),
    "] (in process).\n"
);

/// What makeindex prints after a fatal error in its arguments.
pub const USAGE: &str =
    "Usage: makeindex [-ilqrcgLT] [-s sty] [-o ind] [-t log] [-p num] [idx0 idx1 ...]\n";

/// Options of a run: those of the makeindex command line.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Options {
    /// The input files (`.idx` added to a name without extension that is
    /// not found as it is). The first names the outputs.
    pub inputs: Vec<String>,
    /// `-s`: the style file.
    pub style: Option<String>,
    /// `-o`: the output file (default: the first input's base name with
    /// `.ind`).
    pub output: Option<String>,
    /// `-t`: the transcript (default: with `.ilg`).
    pub transcript: Option<String>,
    /// `-p`: the starting page: a number, or `any`, `odd`, `even` (from
    /// the document's log).
    pub start_page: Option<String>,
    /// `-c`: blanks at the ends of keys removed, runs of blanks made one.
    pub compress_blanks: bool,
    /// `-g`: German ordering (DIN 5007): lower case first, numbers last,
    /// `"a` sorted as `ae` and so on. The style must change the quote
    /// character.
    pub german: bool,
    /// `-l`: letter ordering: spaces ignored in the sort.
    pub letter_ordering: bool,
    /// `-r`: no implicit page ranges.
    pub no_ranges: bool,
    /// `-q`: nothing on the terminal (see [`Output::terminal`]).
    pub quiet: bool,
}

/// What a run produced.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Output {
    /// The `.ind` file and its name; empty when no entry was accepted
    /// (makeindex leaves it so), `None` when a fatal error came first.
    pub ind: Option<(String, Vec<u8>)>,
    /// The transcript (`.ilg` file) and its name.
    pub ilg: (String, Vec<u8>),
    /// What makeindex writes on its standard error: its progress unless
    /// quiet, and the messages of fatal errors.
    pub terminal: Vec<u8>,
    /// The errors and warnings, also in the transcript.
    pub diagnostics: Vec<Diagnostic>,
    /// The outcome.
    pub status: Status,
}

impl Output {
    /// The number of diagnostics of a severity.
    pub fn count(&self, severity: Severity) -> usize {
        self.diagnostics
            .iter()
            .filter(|d| d.severity == severity)
            .count()
    }
}

/// The outcome of a run.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Status {
    /// No warnings or errors.
    #[default]
    Spotless,
    /// Warnings only (in the merging of page numbers).
    Warnings,
    /// Rejected entries or style errors.
    Errors,
    /// An error that stopped the run.
    Fatal,
}

impl Status {
    /// makeindex's exit status: 1 after a fatal error, else 0 (rejected
    /// entries and warnings included).
    pub fn code(self) -> i32 {
        if self == Status::Fatal { 1 } else { 0 }
    }
}

/// Severity of a diagnostic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    /// Something makeindex worked around (an unmatched range).
    Warning,
    /// An entry rejected, a style parameter ignored.
    Error,
}

/// A warning or an error, with its place in an input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    /// Its severity.
    pub severity: Severity,
    /// The message, without the place.
    pub message: String,
    /// The input file.
    pub file: Option<String>,
    /// The line number in that file (1-based).
    pub line: Option<u32>,
}

/// Why a run could not produce an [`Output`] (makeindex then writes no
/// file).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// An input file or the style was not found; the message is
    /// makeindex's.
    #[error("{0}")]
    NotFound(String),
    /// The command line is not one makeindex accepts.
    #[error("{0}")]
    Usage(String),
}

/// The name without its directory.
fn base_name(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or(name)
}

/// The name without its extension (makeindex names its outputs after the
/// first input).
fn stem(name: &str) -> &str {
    let base = base_name(name);
    match base.rfind('.') {
        Some(i) if i > 0 => &name[..name.len() - (base.len() - i)],
        _ => name,
    }
}

/// Runs makeindex.
pub fn run(files: &dyn FileAccess, options: &Options) -> Result<Output, Error> {
    // The inputs, found first: a missing one stops makeindex before it
    // writes anything.
    let mut inputs = Vec::new();
    for name in &options.inputs {
        if let Some((_, data)) = files.read(name, FileKind::Idx) {
            inputs.push((name.clone(), data));
            continue;
        }
        let has_ext = base_name(name).contains('.');
        let with = format!("{name}.idx");
        match (!has_ext)
            .then(|| files.read(&with, FileKind::Idx))
            .flatten()
        {
            Some((_, data)) => inputs.push((with, data)),
            None => {
                return Err(Error::NotFound(if has_ext {
                    format!("Input index file {name} not found.")
                } else {
                    format!("Couldn't find input index file {name} nor {name}.idx.")
                }));
            }
        }
    }
    let Some(first) = inputs.first().map(|(n, _)| n.clone()) else {
        return Err(Error::Usage("No input file.".into()));
    };
    let base = stem(&first).to_owned();
    // The style: `-s`, else `<base>.mst` for a single input.
    let style_file = match &options.style {
        Some(s) => match files.read(s, FileKind::Ist) {
            Some(f) => Some(f),
            None => {
                let with = format!("{s}.ist");
                match (!base_name(s).contains('.'))
                    .then(|| files.read(&with, FileKind::Ist))
                    .flatten()
                {
                    Some(f) => Some(f),
                    None => {
                        return Err(Error::NotFound(format!("Index style file {s} not found.")));
                    }
                }
            }
        },
        None if inputs.len() == 1 => files.read(&format!("{base}.mst"), FileKind::Ist),
        None => None,
    };
    let ind_name = options
        .output
        .clone()
        .unwrap_or_else(|| format!("{base}.ind"));
    let ilg_name = options
        .transcript
        .clone()
        .unwrap_or_else(|| format!("{base}.ilg"));
    let mut log = log::Log::new(options.quiet);
    let fatal = |log: log::Log, ind: Option<Vec<u8>>, msg: String| {
        let mut term = log.term;
        term.extend_from_slice(msg.as_bytes());
        term.push(b'\n');
        term.extend_from_slice(USAGE.as_bytes());
        Output {
            ind: ind.map(|d| (ind_name.clone(), d)),
            ilg: (ilg_name.clone(), log.ilg),
            terminal: term,
            diagnostics: log.diagnostics,
            status: Status::Fatal,
        }
    };
    // The starting page.
    let start_page = match options.start_page.as_deref() {
        Some(p @ ("any" | "odd" | "even")) => {
            let log_name = format!("{base}.log");
            let Some((_, data)) = files.read(&log_name, FileKind::Log) else {
                return Ok(fatal(
                    log,
                    Some(Vec::new()),
                    format!("Source log file {log_name} not found."),
                ));
            };
            last_page(&data).map(|n| {
                let n = n + 1;
                let n = match p {
                    "odd" if n % 2 == 0 => n + 1,
                    "even" if n % 2 != 0 => n + 1,
                    _ => n,
                };
                n.to_string().into_bytes()
            })
        }
        Some(p) => Some(p.as_bytes().to_vec()),
        None => None,
    };
    log.both(BANNER.as_bytes());
    let mut style = style::Style::default();
    if let Some((name, data)) = &style_file {
        style::read(&mut style, name, data, &mut log);
    }
    if options.german && style.quote == b'"' {
        return Ok(fatal(
            log,
            Some(Vec::new()),
            "Option -g invalid, quote character must be different from '\"'.".into(),
        ));
    }
    let scan_options = scan::ScanOptions {
        compress: options.compress_blanks,
        german: options.german,
    };
    let mut entries = Vec::new();
    let mut pages = page::Parser::default();
    let (mut accepted, mut rejected) = (0, 0);
    let names: Vec<String> = inputs.iter().map(|(n, _)| n.clone()).collect();
    for (i, (name, data)) in inputs.iter().enumerate() {
        let (a, r) = scan::scan(
            name,
            i,
            data,
            &style,
            &scan_options,
            &mut pages,
            &mut entries,
            &mut log,
        );
        accepted += a;
        rejected += r;
    }
    if inputs.len() > 1 {
        log.both(
            format!(
                "Overall {} files read ({accepted} entries accepted, {rejected} rejected).\n",
                inputs.len()
            )
            .as_bytes(),
        );
    }
    let ind = if entries.is_empty() {
        log.both(format!("Nothing written in {ind_name}.\n").as_bytes());
        Vec::new()
    } else {
        let order = sort::Order {
            german: options.german,
            letter: options.letter_ordering,
        };
        log.both(b"Sorting entries...");
        let mut cmp = |a: &scan::Entry, b: &scan::Entry| sort::compare_entries(a, b, order);
        let mut dots = 0usize;
        let mut dot = || dots += 1;
        let n = sort::Sorter::sort(&mut entries, &mut cmp, &mut dot);
        log.both(".".repeat(dots).as_bytes());
        if dots > 0 {
            log.set_nl();
        }
        log.both(format!("done ({n} comparisons).\n").as_bytes());
        let wopts = write::WriteOptions {
            no_ranges: options.no_ranges,
            start_page: start_page.as_deref(),
            order,
            inputs: &names,
            output: &ind_name,
        };
        let data = write::write(&entries, &style, &wopts, &mut log);
        log.both(format!("Output written in {ind_name}.\n").as_bytes());
        data
    };
    log.both(format!("Transcript written in {ilg_name}.\n").as_bytes());
    let status = if log
        .diagnostics
        .iter()
        .any(|d| d.severity == Severity::Error)
    {
        Status::Errors
    } else if log.diagnostics.is_empty() {
        Status::Spotless
    } else {
        Status::Warnings
    };
    Ok(Output {
        ind: Some((ind_name, ind)),
        ilg: (ilg_name, log.ilg),
        terminal: log.term,
        diagnostics: log.diagnostics,
        status,
    })
}

/// The last page number of a TeX log: searching backwards, the first
/// `[` followed by digits (`[12]`, `[12 <./a.png>]`).
fn last_page(log: &[u8]) -> Option<i64> {
    let mut end = log.len();
    while let Some(open) = log[..end].iter().rposition(|&c| c == b'[') {
        let digits: Vec<u8> = log[open + 1..]
            .iter()
            .take_while(|c| c.is_ascii_digit())
            .copied()
            .collect();
        if !digits.is_empty() {
            return std::str::from_utf8(&digits).ok()?.parse().ok();
        }
        end = open;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index(idx: &str) -> String {
        let mut files = MemFiles::new();
        files.insert("t.idx", idx);
        let out = run(
            &files,
            &Options {
                inputs: vec!["t".into()],
                quiet: true,
                ..Default::default()
            },
        )
        .unwrap();
        String::from_utf8(out.ind.unwrap().1).unwrap()
    }

    #[test]
    fn items_and_ranges() {
        let ind = index(
            "\\indexentry{alpha}{1}\n\\indexentry{alpha}{2}\n\\indexentry{alpha}{3}\n\
             \\indexentry{beta|textbf}{4}\n\\indexentry{gamma!delta}{5}\n",
        );
        assert_eq!(
            ind,
            "\\begin{theindex}\n\n  \\item alpha, 1--3\n\n  \\indexspace\n\n  \
             \\item beta, \\textbf{4}\n\n  \\indexspace\n\n  \\item gamma\n    \
             \\subitem delta, 5\n\n\\end{theindex}\n"
        );
    }

    #[test]
    fn last_page_of_a_log() {
        assert_eq!(
            last_page(b"foo [1] bar [2]\n [3\n] [x] [17] blah\n"),
            Some(17)
        );
        assert_eq!(last_page(b"no pages"), None);
    }

    #[test]
    fn stems() {
        assert_eq!(stem("a/b.c/job.idx"), "a/b.c/job");
        assert_eq!(stem("job"), "job");
    }
}
