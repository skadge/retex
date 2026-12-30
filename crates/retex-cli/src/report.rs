//! Presenting diagnostics in the default output mode.
//!
//! Errors and warnings are shown like a compiler's: a headline, the source
//! location with the line and a marker, and a short help text. The full
//! TeX transcript is still written to the log file.

use std::io::Write;

use crate::json::is_bad_box;
use retex_engine::diag::{Diagnostic, Severity};

/// Terminal styles.
#[derive(Clone, Copy)]
struct Style {
    color: bool,
    /// Every message in full (`--verbose`, and in the file of
    /// `--log-file`).
    verbose: bool,
    /// Errors only (`-q`).
    quiet: bool,
    format: Format,
}

impl Style {
    fn new() -> Self {
        Style {
            color: crate::console::color(),
            ..Style::plain()
        }
    }

    /// Without colours.
    fn plain() -> Self {
        Style {
            color: false,
            verbose: config().verbose,
            quiet: config().quiet,
            format: config().format,
        }
    }

    fn paint(&self, code: &str, s: &str) -> String {
        if self.color {
            format!("\x1b[{code}m{s}\x1b[0m")
        } else {
            s.to_owned()
        }
    }
}

/// The span to mark in `source`: the control sequence ending at `column`,
/// or the character before it.
fn marker(source: &str, column: usize) -> (usize, usize) {
    let chars: Vec<char> = source.chars().collect();
    let end = column.min(chars.len());
    if end == 0 {
        return (0, 1);
    }
    let mut start = end;
    while start > 0 && chars[start - 1].is_alphabetic() {
        start -= 1;
    }
    if start > 0 && chars[start - 1] == '\\' && start < end {
        (start - 1, end - start + 1)
    } else {
        (end - 1, 1)
    }
}

/// Writes one diagnostic.
fn write_one(out: &mut impl Write, s: &Style, d: &Diagnostic) {
    if s.format == Format::Short {
        write_short(out, s, d, &head(s, d.severity));
        return;
    }
    write_headed(out, s, d, &human_head(s, d));
}

/// The word heading a diagnostic of `severity`.
fn head(s: &Style, severity: Severity) -> String {
    match severity {
        Severity::Error => s.paint("1;31", "error"),
        Severity::Warning => s.paint("1;33", "warning"),
        Severity::Note => s.paint("1;32", "note"),
    }
}

/// The word heading `d` in the human format. The short format keeps
/// `warning` for a bad box: editors know the word.
fn human_head(s: &Style, d: &Diagnostic) -> String {
    if is_bad_box(d) {
        s.paint("1;33", "bad box")
    } else {
        head(s, d.severity)
    }
}

/// The hints shown at most; the others are counted.
const MAX_HINTS: usize = 5;

/// Writes the hints about the document's source.
fn write_hints(out: &mut impl Write, s: &Style, hints: &[retex_lsp::lint::Hint], all: bool) {
    // The same hint again: its places are listed with the first. Minor
    // hints (capitals in titles) of the same kind, which say the same in
    // their help, are one group too.
    let mut groups: Vec<(Diagnostic, Vec<String>)> = Vec::new();
    for h in hints {
        let same =
            |d: &Diagnostic| d.message == h.message || (h.minor && d.help.first() == Some(&h.help));
        match groups.iter_mut().find(|(d, _)| same(d)) {
            Some((d, more)) if d.file.as_deref() == Some(h.file.as_str()) => {
                more.push(h.line.to_string())
            }
            Some((_, more)) => more.push(format!("{}:{}", h.file, h.line)),
            None => groups.push((h.diagnostic(), Vec::new())),
        }
    }
    let shown = if all { groups.len() } else { MAX_HINTS };
    for (d, more) in groups.iter_mut().take(shown) {
        if !more.is_empty() {
            let n = more.len();
            let list = more.iter().take(5).cloned().collect::<Vec<_>>().join(", ");
            let tail = if n > 5 {
                format!(" and {} more", n - 5)
            } else {
                String::new()
            };
            let lines = if more.iter().all(|m| !m.contains(':')) {
                if n == 1 { "on line " } else { "on lines " }
            } else {
                "at "
            };
            d.notes.push(format!("also {lines}{list}{tail}"));
        }
        if s.format == Format::Short {
            write_short(out, s, d, &s.paint("1;36", "hint"));
        } else {
            write_headed(out, s, d, &s.paint("1;36", "hint"));
        }
    }
    let hints = groups;
    if hints.len() > shown {
        let _ = writeln!(
            out,
            "{}: {} (RETEX_HINTS=all shows them all, RETEX_HINTS=0 none)\n",
            s.paint("1;36", "hint"),
            match hints.len() - MAX_HINTS {
                1 => "1 more kind of hint".to_owned(),
                n => format!("{n} more kinds of hints"),
            }
        );
    }
}

/// The hints to show for the document named on the command line.
fn document_hints() -> Vec<retex_lsp::lint::Hint> {
    let setting = std::env::var("RETEX_HINTS").unwrap_or_default();
    if setting == "0" {
        return Vec::new();
    }
    let Some(main) = crate::explain::main_file_name() else {
        return Vec::new();
    };
    let root = std::env::current_dir().unwrap_or_default();
    retex_lsp::lint::hints_with(&root, &main, crate::explain::title_case())
}

/// Writes `d` on one line, as GNU programs and compilers write messages,
/// which editors and terminals recognize: `file:line:col: kind: message
/// (help)`.
fn write_short(out: &mut impl Write, s: &Style, d: &Diagnostic, kind: &str) {
    let place = match (&d.file, d.line) {
        (Some(f), Some(l)) => {
            let col = column(d).map(|c| format!(":{c}")).unwrap_or_default();
            let text = format!("{}:{l}{col}", shown_path(f));
            let url = crate::console::file_url(f, d.line, column(d));
            format!("{}: ", crate::console::link(&url, &text))
        }
        (Some(f), None) => format!("{}: ", shown_path(f)),
        _ => "retex: ".to_owned(),
    };
    let origin = d
        .origin
        .as_ref()
        .map(|o| format!(" ({o})"))
        .unwrap_or_default();
    let help = if d.help.is_empty() {
        String::new()
    } else {
        format!(" ({})", d.help.join("; "))
    };
    let _ = writeln!(
        out,
        "{}{kind}{origin}: {}{help}",
        s.paint("1", &place),
        d.message
    );
}

/// The column of `d`'s marker, from 1.
fn column(d: &Diagnostic) -> Option<usize> {
    match (&d.source, d.column) {
        (Some(src), Some(c)) => Some(marker(src, c).0 + 1),
        _ => None,
    }
}

/// Writes one diagnostic headed `head`.
fn write_headed(out: &mut impl Write, s: &Style, d: &Diagnostic, head: &str) {
    let origin = d
        .origin
        .as_ref()
        .map(|o| format!(" ({o})"))
        .unwrap_or_default();
    let message = d
        .message
        .strip_prefix("LaTeX Error: ")
        .unwrap_or(&d.message);
    let _ = writeln!(out, "{head}{origin}: {}", s.paint("1", message));
    if let Some(file) = &d.file {
        let line = d.line.map(|l| format!(":{l}")).unwrap_or_default();
        let col = match (&d.source, d.column) {
            (Some(src), Some(c)) => format!(":{}", marker(src, c).0 + 1),
            _ => String::new(),
        };
        let place = crate::console::link(
            &crate::console::file_url(file, d.line, column(d)),
            &format!("{}{line}{col}", shown_path(file)),
        );
        let _ = writeln!(out, "  {} {place}", s.paint("1;34", "-->"));
        if let (Some(src), Some(c), Some(l)) = (&d.source, d.column, d.line) {
            let n = l.to_string();
            let pad = " ".repeat(n.len());
            let (start, len) = marker(src, c);
            // On a terminal, a long line is cut to the window around the
            // marker.
            let room = crate::console::interactive()
                .then(crate::console::width)
                .flatten()
                .map_or(usize::MAX, |w| w.saturating_sub(n.len() + 4));
            let (src, start) = fit_line(src.trim_end(), start, room);
            let _ = writeln!(out, "{pad} {}", s.paint("1;34", "|"));
            let _ = writeln!(
                out,
                "{} {} {}",
                s.paint("1;34", &n),
                s.paint("1;34", "|"),
                src
            );
            let _ = writeln!(
                out,
                "{pad} {} {}{}",
                s.paint("1;34", "|"),
                " ".repeat(start),
                s.paint("1;31", &"^".repeat(len))
            );
        }
    }
    let width = text_width();
    // Notes and help: blocks marked by a bar (blue, yellow), the help's
    // first line headed `help:`.
    let note_bar = s.paint("1;34", "│");
    for n in &d.notes {
        for l in wrap(n, width.saturating_sub(6)) {
            let _ = writeln!(out, "  {note_bar} {l}");
        }
    }
    let bar = s.paint("1;33", "│");
    for (k, h) in d.help.iter().enumerate() {
        for (i, l) in wrap(h, width.saturating_sub(12)).iter().enumerate() {
            let lead = if k == 0 && i == 0 {
                format!("{} ", s.paint("1;33", "help:"))
            } else {
                "      ".to_owned()
            };
            let _ = writeln!(out, "  {bar} {lead}{l}");
        }
    }
    let _ = writeln!(out);
}

/// `line` cut to `room` characters around the span marked from `start`,
/// with `…` where it is cut; and the start of the span in what is
/// returned.
fn fit_line(line: &str, start: usize, room: usize) -> (String, usize) {
    let chars: Vec<char> = line.chars().collect();
    if chars.len() <= room {
        return (line.to_owned(), start);
    }
    let room = room.max(20);
    // Some context before the span, as much as fits after it.
    let mut from = start.saturating_sub(room / 3);
    let to = (from + room).min(chars.len());
    from = from.min(to.saturating_sub(room));
    let mut text = String::new();
    let mut shift = from;
    let (mut a, mut b) = (from, to);
    if a > 0 {
        text.push('…');
        a += 1;
        shift = a - 1;
    }
    if b < chars.len() {
        b -= 1;
    }
    text.extend(&chars[a..b.max(a)]);
    if b < chars.len() {
        text.push('…');
    }
    (text, start.saturating_sub(shift))
}

/// The width to wrap notes and help at: the terminal's, at most 100.
fn text_width() -> usize {
    crate::console::width().unwrap_or(100).clamp(40, 100)
}

/// `text` broken into lines of at most `width` characters, at spaces.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut cur = String::new();
    for word in text.split(' ') {
        if !cur.is_empty() && cur.chars().count() + 1 + word.chars().count() > width {
            lines.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(word);
    }
    lines.push(cur);
    lines
}

/// The errors shown while the job runs (at terminal prompts, as they
/// happen), in this pass or earlier ones: not shown again.
static SHOWN: std::sync::Mutex<std::collections::BTreeSet<ErrorKey>> =
    std::sync::Mutex::new(std::collections::BTreeSet::new());

/// The number of errors of the pass when [`live`] last looked.
static SEEN_ERRORS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Forgets the errors shown and the build notes of earlier builds (the
/// library runs several in one process).
pub fn reset() {
    shown().clear();
    SEEN_ERRORS.store(0, std::sync::atomic::Ordering::Relaxed);
    BUILD_NOTES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
}

/// Forgets what a pass that is abandoned (the build runs again as
/// pdflatex) reported: the errors shown while it ran, and the files it
/// missed. Returns the number of errors it showed.
pub fn abandon_pass() -> usize {
    SEEN_ERRORS.store(0, std::sync::atomic::Ordering::Relaxed);
    crate::texlive::forget_lacking();
    std::mem::take(&mut *shown()).len()
}

/// An error's message, file and line.
pub type ErrorKey = (String, Option<String>, Option<u32>);

fn key(d: &Diagnostic) -> ErrorKey {
    (d.message.clone(), d.file.clone(), d.line)
}

fn shown() -> std::sync::MutexGuard<'static, std::collections::BTreeSet<ErrorKey>> {
    SHOWN.lock().unwrap_or_else(|e| e.into_inner())
}

/// The errors shown so far, for the driver (passes resumed from a
/// snapshot run in another process).
pub fn shown_errors() -> Vec<ErrorKey> {
    shown().iter().cloned().collect()
}

/// Adds errors shown by another process.
pub fn add_shown(keys: &[ErrorKey]) {
    shown().extend(keys.iter().cloned());
}

/// A new pass starts.
pub fn new_pass() {
    SEEN_ERRORS.store(0, std::sync::atomic::Ordering::Relaxed);
}

/// Shows the errors recorded so far that were not shown yet, except those
/// on the last line reached: what follows may still explain them (LaTeX
/// reports `\verb` in an argument after the errors it caused).
pub fn live(diagnostics: &[Diagnostic]) {
    if config().format == Format::Json {
        return;
    }
    let errors = diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .count();
    if errors == SEEN_ERRORS.swap(errors, std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let Some(last) = diagnostics.last() else {
        return;
    };
    let upto = diagnostics
        .iter()
        .rposition(|d| d.file != last.file || d.line != last.line)
        .map_or(0, |i| i + 1);
    if upto == 0 {
        // Look again with the next error.
        SEEN_ERRORS.store(0, std::sync::atomic::Ordering::Relaxed);
        return;
    }
    let explained =
        crate::explain::explain(&diagnostics[..upto], &crate::explain::Context::current());
    let new: Vec<&Diagnostic> = {
        let mut seen = shown();
        explained
            .iter()
            .filter(|d| d.severity == Severity::Error && seen.insert(key(d)))
            .collect()
    };
    if new.is_empty() {
        return;
    }
    let _hold = crate::progress::hold(false);
    let s = Style::new();
    let mut out = crate::console::Text(std::io::stderr().lock());
    for d in new {
        write_one(&mut out, &s, d);
    }
    let _ = out.flush();
}

/// Writes a diagnostic on one line, `retex: file:line: message`, in
/// compatibility mode (BibTeX's errors).
pub fn plain(d: &Diagnostic) {
    let place = match (&d.file, d.line) {
        (Some(f), Some(l)) => format!("{}:{l}: ", shown_path(f)),
        (Some(f), None) => format!("{}: ", shown_path(f)),
        _ => String::new(),
    };
    let kind = head(&Style::plain(), d.severity);
    let origin = d.origin.as_deref().unwrap_or("retex");
    eprintln!(
        "retex: {place}{kind} ({origin}): {}",
        crate::console::ascii_if_needed(&d.message)
    );
}

/// Writes a diagnostic made before any pass (about the command line, the
/// TeX Live used): with `-q`, only an error.
pub fn early(d: &Diagnostic) {
    if LOG_FILE.get().is_some() {
        let mut early = EARLY.lock().unwrap_or_else(|e| e.into_inner());
        early.push(d.clone());
    }
    if config().format == Format::Json {
        crate::json::diagnostic(d, false, json_span(d)).emit();
        return;
    }
    if config().quiet && d.severity != Severity::Error {
        return;
    }
    let s = Style::new();
    let mut out = crate::console::Text(std::io::stderr().lock());
    write_one(&mut out, &s, d);
    let _ = out.flush();
}

/// Reports an error that ends a build before its pass runs (the format
/// cannot be built or loaded): `retex: message` on stderr, and with
/// `--message-format=json` also an error record, since a reader of the
/// records (the worker, whose child's stderr goes nowhere) sees nothing
/// else.
pub fn fatal(message: &str) {
    eprintln!("retex: {message}");
    if let Some(path) = LOG_FILE.get() {
        let _ = std::fs::write(path, format!("retex: {message}\n"));
    }
    if config().format == Format::Json {
        let d = Diagnostic::new(Severity::Error, message);
        crate::json::diagnostic(&d, false, None).emit();
    }
}

/// With `--message-format=json`, the `finished` record of a build that
/// ended before its first pass ran (after [`fatal`], or cancelled while
/// it built the format). A process of `--serve` waits for its next
/// request after a build, so without the record the worker would wait
/// for it forever (#107).
pub fn ended_before_pass(cancelled: bool) {
    if config().format != Format::Json {
        return;
    }
    crate::json::Object::new("finished")
        .str("status", if cancelled { "cancelled" } else { "failed" })
        .opt_str("output", None)
        .num("pages", None)
        .num("bytes", None)
        .num("passes", Some(0.0))
        .num("errors", Some(if cancelled { 0.0 } else { 1.0 }))
        .num("warnings", Some(0.0))
        .num("bad_boxes", Some(0.0))
        .opt_str("log", None)
        .raw(
            "texlive",
            &crate::texlive::json().unwrap_or_else(|| "null".to_owned()),
        )
        .num("version", Some(f64::from(crate::json::VERSION)))
        .emit();
}

/// The prompt hook of an interactive run: shows the diagnostics recorded
/// since the last prompt, then what the terminal is waiting for.
pub fn before_prompt(diagnostics: &[Diagnostic], prompt: &str) -> bool {
    let _hold = crate::progress::hold(true);
    let s = Style::new();
    let mut out = crate::console::Text(std::io::stderr().lock());
    let mut shown = crate::explain::explain(diagnostics, &crate::explain::Context::current());
    // Errors already shown at an earlier prompt are not shown again.
    {
        let mut seen = self::shown();
        shown.retain(|d| d.severity != Severity::Error || seen.insert(key(d)));
    }
    for d in &shown {
        write_one(&mut out, &s, d);
    }
    let error_shown = shown.iter().any(|d| d.severity == Severity::Error);
    if prompt.is_empty() && !error_shown {
        // The error repeats one already reported: no need to ask.
        return false;
    }
    if prompt.is_empty() {
        let _ = writeln!(
            out,
            "  {} press Enter to continue, X to stop, H for TeX's own help, I<text> to insert <text>",
            s.paint("1;36", "=")
        );
    } else {
        let _ = write!(out, "{prompt}");
    }
    let _ = out.flush();
    true
}

/// `--message-format`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Format {
    /// A headline, the source line with a marker, notes and help.
    #[default]
    Human,
    /// One line per diagnostic, `file:line:col: error: message`.
    Short,
    /// JSON Lines on stdout (see [`crate::json`]).
    Json,
}

/// How messages are written, from the command line.
#[derive(Clone, Copy, Debug, Default)]
pub struct Config {
    /// `--message-format`.
    pub format: Format,
    /// `-q`: errors only, and the summary only for a failed build.
    pub quiet: bool,
    /// `--verbose`: every warning in full, the passes and the tools run.
    pub verbose: bool,
    /// `--no-clear`: `--watch` does not clear the screen.
    pub no_clear: bool,
    /// `--notify`: `--watch` notifies when the state of the document
    /// changes.
    pub notify: bool,
}

static CONFIG: std::sync::OnceLock<Config> = std::sync::OnceLock::new();

/// Sets how messages are written, before anything is.
pub fn configure(c: Config) {
    let _ = CONFIG.set(c);
}

/// How messages are written.
pub fn config() -> Config {
    CONFIG.get().copied().unwrap_or_default()
}

/// Whether the tools run between passes (BibTeX, makeindex) are named on
/// their own lines: with `--verbose` (in compatibility mode too, whose
/// output is otherwise Lua\TeX's).
pub fn name_tools() -> bool {
    config().verbose
}

/// How a build ended, for its summary.
pub struct Outcome<'a> {
    /// The output file written: name, pages, bytes.
    pub output: Option<&'a (String, u32, u64)>,
    /// A second file written from the output (`-output-format=pdf,pdf-x4`:
    /// the PDF/X): name, bytes.
    pub also: Option<(String, u64)>,
    /// With no output written, the output file of an earlier build, kept
    /// as it was.
    pub kept: Option<String>,
    /// The directory of the output file.
    pub dir: String,
    /// The log file.
    pub log: &'a str,
    /// The time the build took.
    pub seconds: f64,
    /// The passes run.
    pub passes: u32,
    /// For a build of `--watch`: what started it.
    pub watch: Option<WatchBuild>,
    /// For a PDF/X: its checks, listed before the last line.
    pub checks: Option<crate::preflight::Summary>,
    /// For a tagged PDF (`--accessible`, or a document that turns
    /// tagging on): its file, and how far the checks of its accessibility
    /// went.
    pub accessibility: Option<(String, crate::a11y::Read)>,
    /// Why the document ran as a pdflatex document, when it did in the
    /// default mode (`\\pdfoutput=1, d.tex:1`).
    pub identity: Option<&'a str>,
    /// Whether the build was cancelled (a library or worker build).
    pub cancelled: bool,
    /// Whether nothing was built, the output being up to date.
    pub up_to_date: bool,
}

/// A build of `--watch`.
#[derive(Clone, Debug, Default)]
pub struct WatchBuild {
    /// The document.
    pub document: String,
    /// The file whose change started the build (`None`: the first).
    pub changed: Option<String>,
    /// Where the build resumed (`from page 3`), if not from the start.
    pub resumed: Option<String>,
    /// Whether the program restarted for it (the preamble changed).
    pub restarted: bool,
    /// The errors of the previous build.
    pub previous_errors: Option<usize>,
}

/// Messages about the build that belong with its summary (`--watch`
/// clears the screen before it): written just before it.
static BUILD_NOTES: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Adds a message shown with the build's summary.
pub fn build_note(msg: String) {
    BUILD_NOTES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(msg);
}

/// The time of day, `22:14:05`, local.
fn time_of_day() -> String {
    let t = retex_engine::clock::now();
    let secs = (t + retex_engine::clock::local_offset(t)).rem_euclid(86_400);
    format!("{:02}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
}

/// After a build of `--watch` on a terminal (`terminal`): the window
/// title says whether the document is fine, so that a tab in the
/// background shows it; with `--notify`, a notification when that
/// changes.
fn watch_signals(w: &WatchBuild, errors: usize, output: bool, terminal: bool) {
    let ok = errors == 0 && output;
    if terminal {
        let mark = if ok { "✓" } else { "✗" };
        crate::console::set_title(&format!("{mark} {} — retex", w.document));
    }
    let was_ok = w.previous_errors.map(|n| n == 0);
    if config().notify && crate::console::interactive() && was_ok.is_some_and(|was| was != ok) {
        let msg = if ok {
            format!("{}: fixed", w.document)
        } else {
            format!("{}: {}", w.document, plural(errors.max(1), "error"))
        };
        crate::console::notify(&msg);
    }
}

/// The start of a build's report in `--watch`. On a terminal, the screen
/// is cleared (the scrollback keeps the previous builds) within a
/// synchronized update, which ends after the summary, so that the screen
/// does not flicker; a header names the document. Otherwise (a pipe,
/// `--no-clear`), a rule line with the time and the cause separates the
/// builds.
fn watch_header(out: &mut impl Write, s: &Style, w: &WatchBuild, clear: bool) {
    if clear {
        let _ = write!(out, "\x1b[?2026h\x1b[H\x1b[2J");
        let width = crate::console::width().unwrap_or(80);
        let left = format!("retex --watch {}", w.document);
        let right = if cfg!(unix) && std::io::IsTerminal::is_terminal(&std::io::stdin()) {
            "Enter: full rebuild · Ctrl-C: stop"
        } else {
            "Ctrl-C to stop"
        };
        let pad = width
            .saturating_sub(left.chars().count() + right.chars().count() + 1)
            .max(2);
        let _ = writeln!(
            out,
            "{}{}{}\n",
            s.paint("1", &left),
            " ".repeat(pad),
            s.paint("2", right)
        );
        return;
    }
    let cause = match (&w.changed, w.restarted) {
        (Some(c), true) => format!("{c} changed (preamble): full rebuild"),
        (Some(c), false) => format!("{c} changed"),
        (None, true) => "full rebuild".to_owned(),
        (None, false) => format!("building {}", w.document),
    };
    let head = format!("-- {} {cause} ", time_of_day());
    let width = crate::console::width().unwrap_or(72).min(72);
    let fill = "-".repeat(width.saturating_sub(head.chars().count()));
    let _ = writeln!(out, "{}", s.paint("2", &format!("{head}{fill}")));
}

/// The errors, and then the warnings, shown in full; as many again are
/// shown on one line each, and the rest counted.
const MAX_FULL: usize = 10;

/// Minor warnings are shown in full when there are at most this many.
const MAX_FULL_MINOR: usize = 3;

/// Whether `d` is minor: about the layout (lines too wide or stretched,
/// floats moved), where nothing is wrong with the document's code, or
/// BibTeX's remarks on entries (empty fields). There are often many, so
/// they are shown on one line each.
fn is_minor(d: &Diagnostic) -> bool {
    d.fact("layout").is_some() || d.fact("minor").is_some()
}

/// A file name as shown: without a leading `./`.
fn shown_path(file: &str) -> &str {
    file.strip_prefix("./").unwrap_or(file)
}

/// Whether `file` is one of the document's: in the working directory, and
/// not in a TeX tree there (the TeX Live trees are all `texmf…`; in the
/// browser version the working directory is the root, the TeX tree in it).
fn is_document_file(file: &str, cwd: &std::path::Path) -> bool {
    let p = std::path::Path::new(file);
    let inside = p.is_relative() || p.starts_with(cwd);
    let rel = p.strip_prefix(cwd).unwrap_or(p);
    inside
        && !rel
            .components()
            .any(|c| c.as_os_str().to_string_lossy().starts_with("texmf"))
}

/// Whether a note located in the document's files was written by the
/// document: not by a package's code run from a hook at
/// `\begin{document}` or `\end{…}` (the macro the document's text called
/// is then `\document`, `\end`, or a kernel macro with `@`), nor LaTeX's
/// prompt for another file name.
fn is_document_note(d: &Diagnostic) -> bool {
    // A robust command's inner macro has a space at the end (`\end `).
    let hook = d.fact("called").map(str::trim_end).is_some_and(|m| {
        matches!(m, "document" | "enddocument" | "begin" | "end") || m.contains(['@', '_', ':'])
    });
    !hook && d.message != "Enter file name:"
}

/// Writes `d` on one line: the headline and the location.
fn write_compact(out: &mut impl Write, s: &Style, d: &Diagnostic) {
    if s.format == Format::Short {
        return write_one(out, s, d);
    }
    let head = human_head(s, d);
    let origin = d
        .origin
        .as_ref()
        .map(|o| format!(" ({o})"))
        .unwrap_or_default();
    let place = match (&d.file, d.line) {
        (Some(f), Some(l)) => format!("{}:{l}", shown_path(f)),
        (Some(f), None) => shown_path(f).to_owned(),
        _ => String::new(),
    };
    let place = match &d.file {
        Some(f) => format!(
            "  {}",
            s.paint(
                "2",
                &crate::console::link(&crate::console::file_url(f, d.line, None), &place)
            )
        ),
        None => place,
    };
    let _ = writeln!(out, "{head}{origin}: {}{place}", d.message);
}

/// `n` and `word`, plural if need be.
fn plural(n: usize, word: &str) -> String {
    match (n, word.ends_with(['s', 'x'])) {
        (1, _) => format!("1 {word}"),
        (_, true) => format!("{n} {word}es"),
        _ => format!("{n} {word}s"),
    }
}

/// Writes `ds` (errors, warnings or bad boxes, `kind` naming them): the first in
/// full, the next ones (and minor warnings) on one line each, the rest
/// counted. The count names `--verbose` and not the log, which has
/// TeX's messages (`Underfull \vbox`) and none of BibTeX's (#124).
fn write_some(out: &mut impl Write, s: &Style, ds: &[&Diagnostic], kind: &str) {
    let all = s.verbose;
    // A few minor warnings are shown in full, with their help.
    let few = ds.iter().filter(|d| is_minor(d)).count() <= MAX_FULL_MINOR;
    let (full, compact): (Vec<&Diagnostic>, Vec<&Diagnostic>) =
        ds.iter().partition(|d| all || few || !is_minor(d));
    let cap = if all { usize::MAX } else { MAX_FULL };
    for d in full.iter().take(cap) {
        write_one(out, s, d);
    }
    let rest: Vec<&Diagnostic> = full
        .iter()
        .skip(cap)
        .chain(compact.iter())
        .copied()
        .collect();
    for d in rest.iter().take(cap) {
        write_compact(out, s, d);
    }
    let cut = rest.len() > cap;
    if cut {
        let _ = writeln!(
            out,
            "{}",
            s.paint(
                "2",
                &format!(
                    "… and {} (--verbose shows them all, in full)",
                    plural(rest.len() - cap, &format!("more {kind}"))
                )
            )
        );
    }
    if !cut && !compact.is_empty() && s.format == Format::Human {
        let _ = writeln!(
            out,
            "{}",
            s.paint("2", "(--verbose shows these in full, with their help)")
        );
    }
    if !rest.is_empty() && s.format == Format::Human {
        let _ = writeln!(out);
    }
}

/// The messages of a build in `s`' style, without its summary line; those
/// of `seen` (errors) are only counted. `all`: the `diagnostics`, explained. Returns the numbers of errors, of
/// warnings and of bad boxes.
fn write_report(
    out: &mut impl Write,
    s: &Style,
    diagnostics: &[Diagnostic],
    all: &[Diagnostic],
    end: &Outcome,
    notes: &[String],
    seen: &std::collections::BTreeSet<ErrorKey>,
) -> [usize; 3] {
    let errors: Vec<&Diagnostic> = all
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .collect();
    let (boxes, warnings): (Vec<&Diagnostic>, Vec<&Diagnostic>) = all
        .iter()
        .filter(|d| d.severity == Severity::Warning)
        .partition(|d| is_bad_box(d));
    // What the document's own files write to the terminal, or show, in
    // order (package chatter stays in the log).
    if !s.quiet {
        let cwd = std::env::current_dir().unwrap_or_default();
        for d in all.iter().filter(|d| {
            d.severity == Severity::Note
                && d.file.as_deref().is_some_and(|f| is_document_file(f, &cwd))
                && is_document_note(d)
        }) {
            write_compact(out, s, d);
        }
    }
    {
        let new: Vec<&Diagnostic> = errors
            .iter()
            .filter(|d| !seen.contains(&key(d)))
            .copied()
            .collect();
        write_some(out, s, &new, "error");
    }
    if !s.quiet {
        write_some(out, s, &warnings, "warning");
        write_some(out, s, &boxes, "bad box");
        let hints = document_hints();
        write_hints(
            out,
            s,
            &hints,
            std::env::var("RETEX_HINTS").is_ok_and(|v| v == "all"),
        );
    }
    // The run ended at a question asked on the terminal (in nonstop mode).
    if diagnostics.iter().any(|d| {
        d.message == "Emergency stop"
            && d.help
                .iter()
                .any(|h| h.contains("cannot \\read from terminal"))
    }) {
        let _ = writeln!(
            out,
            "{}: the run stopped at the last error, where TeX asks for input on the terminal",
            s.paint("1;31", "retex")
        );
    }
    for n in notes {
        if !s.quiet {
            let _ = writeln!(out, "retex: {n}");
        }
    }
    let failed = !errors.is_empty() || end.output.is_none();
    // Files of TeX Live that were missing, as a whole: which packages,
    // why they were not downloaded, how to get them.
    if let Some(summary) = crate::texlive::summary()
        && (!s.quiet || failed)
    {
        let mut lines = summary.lines.iter();
        if let Some(first) = lines.next() {
            let _ = writeln!(out, "{}: {first}", s.paint("1;31", "retex"));
        }
        for l in lines {
            let _ = writeln!(out, "{l}");
        }
    }
    if let Some(c) = &end.checks
        && !s.quiet
        && s.format == Format::Human
    {
        c.write(out, s.verbose, crate::console::unicode(), s.color);
    }
    if let Some((file, read)) = &end.accessibility
        && !s.quiet
        && s.format == Format::Human
    {
        crate::checks::write(
            out,
            "accessibility checks",
            file,
            "",
            &crate::a11y::checks(*read, all),
            s.verbose,
            crate::console::unicode(),
            s.color,
        );
    }
    [errors.len(), warnings.len(), boxes.len()]
}

/// The file of `--log-file`.
static LOG_FILE: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// Messages written before the passes ([`early`]), for that file.
static EARLY: std::sync::Mutex<Vec<Diagnostic>> = std::sync::Mutex::new(Vec::new());

/// Sets the file of `--log-file`, and empties it: it never has the
/// messages of an earlier build.
pub fn set_log_file(path: &str) -> std::io::Result<()> {
    std::fs::write(path, "")?;
    let _ = LOG_FILE.set(path.into());
    Ok(())
}

/// Writes the file of `--log-file`: every message in full with the
/// summary line, whatever `-q` and `--verbose` say, without colours or
/// hyperlinks.
fn write_log_file(diagnostics: &[Diagnostic], all: &[Diagnostic], end: &Outcome, notes: &[String]) {
    let Some(path) = LOG_FILE.get() else {
        return;
    };
    // TeX's log, or the output, in a build without an auxiliary directory.
    let same = |other: &std::path::Path| {
        crate::jobfiles::normalize(other) == crate::jobfiles::normalize(path)
    };
    let output = end
        .output
        .is_some_and(|o| same(&std::path::Path::new(&end.dir).join(&o.0)));
    if output || same(std::path::Path::new(end.log)) {
        eprintln!(
            "retex: --log-file={}: the build writes a file of this name; messages not written",
            path.display()
        );
        return;
    }
    let mut s = Style::plain();
    (s.verbose, s.quiet) = (true, false);
    if s.format == Format::Json {
        s.format = Format::Human;
    }
    let mut out = Vec::new();
    if let Some(w) = &end.watch {
        watch_header(&mut out, &s, w, false);
    }
    for d in EARLY.lock().unwrap_or_else(|e| e.into_inner()).iter() {
        write_one(&mut out, &s, d);
    }
    let none = std::collections::BTreeSet::new();
    let counts = write_report(&mut out, &s, diagnostics, all, end, notes, &none);
    let _ = writeln!(out, "{}", summary_line(&s, end, counts, false));
    let text = crate::console::without_links(&String::from_utf8_lossy(&out));
    if let Err(e) = std::fs::write(path, text) {
        eprintln!("retex: cannot write {}: {e}", path.display());
    }
}

/// Writes the diagnostics of a build (with `tools`', BibTeX's and
/// makeindex's) and its summary line to stderr: errors first, then
/// warnings, bad boxes, and hints about the source. Returns the number of
/// errors and that of warnings with the bad boxes.
pub fn present(diagnostics: &[Diagnostic], tools: &[Diagnostic], end: &Outcome) -> (usize, usize) {
    crate::progress::sum_up();
    if config().format == Format::Json {
        return present_json(diagnostics, tools, end);
    }
    let _hold = crate::progress::hold(false);
    let s = Style::new();
    let cfg = config();
    let mut out = crate::console::Text(std::io::stderr().lock());
    let clear = end.watch.is_some()
        && crate::console::interactive()
        && !cfg.no_clear
        && cfg.format == Format::Human;
    if let Some(w) = &end.watch {
        watch_header(&mut out, &s, w, clear);
    }
    let ctx = crate::explain::Context::current();
    let all = crate::explain::with_tools(diagnostics, tools, &ctx);
    let notes = std::mem::take(&mut *BUILD_NOTES.lock().unwrap_or_else(|e| e.into_inner()));
    write_log_file(diagnostics, &all, end, &notes);
    // Errors shown while the job ran (at TeX's prompts) are only counted.
    let seen = shown().clone();
    let counts = write_report(&mut out, &s, diagnostics, &all, end, &notes, &seen);
    let [errors, warnings, boxes] = counts;
    let failed = errors > 0 || end.output.is_none();
    if !cfg.quiet || failed || end.watch.is_some() {
        let fancy = crate::console::interactive()
            && crate::console::unicode()
            && cfg.format == Format::Human;
        let _ = writeln!(out, "{}", summary_line(&s, end, counts, fancy));
        if fancy && let Some(w) = &end.watch {
            let cause = match (&w.changed, w.restarted) {
                (Some(c), true) => Some(format!("{c} changed in the preamble: full rebuild")),
                (Some(c), false) => Some(format!("{c} changed")),
                (None, true) => Some("full rebuild".to_owned()),
                (None, false) => None,
            };
            if let Some(c) = cause {
                let _ = writeln!(out, "  {}", s.paint("2", &c));
            }
        }
    }
    if clear {
        let _ = write!(out, "\x1b[?2026l");
    }
    let _ = out.flush();
    drop(out);
    if let Some(w) = &end.watch {
        watch_signals(w, errors, end.output.is_some(), clear);
    }
    (errors, warnings + boxes)
}

/// The marked span of `d`: its column and length, from 1.
fn json_span(d: &Diagnostic) -> Option<(usize, usize)> {
    match (&d.source, d.column) {
        (Some(src), Some(c)) => {
            let (start, len) = marker(src, c);
            Some((start + 1, len))
        }
        _ => None,
    }
}

/// [`present`] for `--message-format=json`: every diagnostic (the notes
/// of the document's files, errors, warnings, hints), then the
/// `finished` record.
fn present_json(diagnostics: &[Diagnostic], tools: &[Diagnostic], end: &Outcome) -> (usize, usize) {
    let ctx = crate::explain::Context::current();
    let all = crate::explain::with_tools(diagnostics, tools, &ctx);
    let notes = std::mem::take(&mut *BUILD_NOTES.lock().unwrap_or_else(|e| e.into_inner()));
    write_log_file(diagnostics, &all, end, &notes);
    let cwd = std::env::current_dir().unwrap_or_default();
    for d in &all {
        let keep = d.severity != Severity::Note
            || (d.file.as_deref().is_some_and(|f| is_document_file(f, &cwd))
                && is_document_note(d));
        if keep {
            crate::json::diagnostic(d, false, json_span(d)).emit();
        }
    }
    for h in document_hints() {
        let d = h.diagnostic();
        let span = h
            .span
            .map(|(a, b)| (a + 1, b - a))
            .or_else(|| json_span(&d));
        crate::json::diagnostic(&d, true, span).emit();
    }
    let errors = all.iter().filter(|d| d.severity == Severity::Error).count();
    let warnings = all
        .iter()
        .filter(|d| d.severity == Severity::Warning)
        .count();
    let boxes = all.iter().filter(|d| is_bad_box(d)).count();
    let status = match (end.output, errors) {
        _ if end.cancelled => "cancelled",
        (None, _) => "failed",
        (Some(_), 0) => "ok",
        _ => "errors",
    };
    if let Some(summary) = &end.checks {
        for c in summary.checks() {
            crate::checks::emit(&c);
        }
    }
    if let Some((_, read)) = &end.accessibility {
        for c in crate::a11y::checks(*read, &all) {
            crate::checks::emit(&c);
        }
    }
    if let Some(summary) = crate::texlive::summary() {
        summary.json.emit();
    }
    crate::json::emit_symbols();
    let mut finished = crate::json::Object::new("finished")
        .str("status", status)
        .opt_str("output", end.output.map(|o| o.0.as_str()))
        .num("pages", end.output.map(|o| f64::from(o.1)))
        .num("bytes", end.output.map(|o| o.2 as f64))
        .opt_str("also_output", end.also.as_ref().map(|o| o.0.as_str()))
        .num("seconds", Some(end.seconds))
        .num("passes", Some(f64::from(end.passes)))
        .num("errors", Some(errors as f64))
        .num("warnings", Some(warnings as f64))
        .num("bad_boxes", Some(boxes as f64))
        .str("log", end.log)
        .str(
            "engine",
            if end.identity.is_some() {
                "pdflatex"
            } else {
                "lualatex"
            },
        )
        .opt_str("engine_reason", end.identity)
        .raw(
            "texlive",
            &crate::texlive::json().unwrap_or_else(|| "null".to_owned()),
        )
        .num("version", Some(f64::from(crate::json::VERSION)));
    if end.up_to_date {
        finished = finished.raw("up_to_date", "true");
    }
    finished.emit();
    (errors, warnings)
}

/// The last line of a build. On a terminal that takes Unicode, a mark
/// (`✓` or `✗`) and the facts separated by `·`; otherwise a sentence
/// starting with `retex:`, as GNU programs write. Zero counts are left
/// out, and so is the log when there is nothing in it to look at.
/// `counts`: the errors, the warnings and the bad boxes.
fn summary_line(s: &Style, end: &Outcome, counts: [usize; 3], fancy: bool) -> String {
    let [errors, warnings, boxes] = counts;
    let ok = errors == 0 && end.output.is_some();
    let show_log = counts != [0; 3] || s.verbose;
    let passes = plural(end.passes as usize, "pass");
    let secs = format!("{:.2} s", end.seconds);
    if fancy {
        let mut parts = Vec::new();
        match (end.output, &end.kept) {
            (Some((name, pages, bytes)), _) => {
                let path = std::path::Path::new(&end.dir).join(name);
                let url = crate::console::file_url(&path.to_string_lossy(), None, None);
                parts.push(s.paint("1", &crate::console::link(&url, name)));
                parts.push(plural(*pages as usize, "page"));
                parts.push(format!("{} KB", bytes.div_ceil(1024)));
                if let Some((name, bytes)) = &end.also {
                    let path = std::path::Path::new(&end.dir).join(name);
                    let url = crate::console::file_url(&path.to_string_lossy(), None, None);
                    parts.push(format!(
                        "{} {} KB",
                        s.paint("1", &crate::console::link(&url, name)),
                        bytes.div_ceil(1024)
                    ));
                }
            }
            (None, Some(name)) => parts.push(format!(
                "{} not updated (the previous one is kept)",
                s.paint("1", name)
            )),
            (None, None) => parts.push("no PDF written".to_owned()),
        }
        let resumed = end.watch.as_ref().and_then(|w| w.resumed.as_deref());
        parts.push(match (end.passes > 1, resumed) {
            _ if end.up_to_date => "up to date (--force builds it again)".to_owned(),
            (true, Some(r)) => format!("{secs} ({r}, {passes})"),
            (false, Some(r)) => format!("{secs} ({r})"),
            (true, None) => format!("{secs} ({passes})"),
            (false, None) => secs,
        });
        if let Some(why) = end.identity {
            parts.push(format!("as pdflatex ({why})"));
        }
        if let Some(n) = end
            .watch
            .as_ref()
            .and_then(|w| w.previous_errors)
            .filter(|&n| n > 0 && errors == 0)
        {
            parts.push(s.paint("1;32", &format!("fixed {}", plural(n, "error"))));
        }
        let mut counts = Vec::new();
        if errors > 0 {
            counts.push(s.paint("1;31", &plural(errors, "error")));
        }
        if warnings > 0 {
            counts.push(s.paint("1;33", &plural(warnings, "warning")));
        }
        if boxes > 0 {
            counts.push(s.paint("33", &plural(boxes, "bad box")));
        }
        if !counts.is_empty() {
            parts.push(counts.join(", "));
        }
        if show_log {
            let url = crate::console::file_url(end.log, None, None);
            parts.push(format!("log {}", crate::console::link(&url, end.log)));
        }
        let mark = if ok {
            s.paint("1;32", "✓")
        } else {
            s.paint("1;31", "✗")
        };
        let time = match &end.watch {
            Some(_) => format!("{} ", time_of_day()),
            None => String::new(),
        };
        return format!("{mark} {time}{}", parts.join(" · "));
    }
    let found: Vec<String> = [(errors, "error"), (warnings, "warning"), (boxes, "bad box")]
        .iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, word)| plural(*n, word))
        .collect();
    let with = match found.split_last() {
        None => String::new(),
        Some((last, [])) => format!(" with {last}"),
        Some((last, first)) => format!(" with {} and {last}", first.join(", ")),
    };
    let what = match (end.output, &end.kept) {
        (Some((name, pages, bytes)), _) => match &end.also {
            Some((also, also_bytes)) => format!(
                "wrote {name} and {also}{with} ({}, {} KB and {} KB)",
                plural(*pages as usize, "page"),
                bytes.div_ceil(1024),
                also_bytes.div_ceil(1024)
            ),
            None => format!(
                "wrote {name}{with} ({}, {} KB)",
                plural(*pages as usize, "page"),
                bytes.div_ceil(1024)
            ),
        },
        (None, Some(name)) => format!("{name} not updated (the previous one is kept){with}"),
        (None, None) => format!("no PDF written{with}"),
    };
    let log = if show_log {
        format!("; log in {}", end.log)
    } else {
        String::new()
    };
    let status = if ok {
        s.paint("1;32", "retex")
    } else {
        s.paint("1;31", "retex")
    };
    let mut resumed = match end.watch.as_ref().and_then(|w| w.resumed.as_deref()) {
        Some(r) => format!(", resumed {r}"),
        None => String::new(),
    };
    if let Some(n) = end
        .watch
        .as_ref()
        .and_then(|w| w.previous_errors)
        .filter(|&n| n > 0 && errors == 0)
    {
        resumed.push_str(&format!(", fixing {}", plural(n, "error")));
    }
    let identity = match end.identity {
        Some(why) => format!(", as pdflatex ({why})"),
        None => String::new(),
    };
    if end.up_to_date
        && let Some((name, pages, bytes)) = end.output
    {
        return format!(
            "{status}: {name} is up to date{with} ({}, {} KB); --force builds it again{log}",
            plural(*pages as usize, "page"),
            bytes.div_ceil(1024)
        );
    }
    format!("{status}: {what} in {secs}, {passes}{resumed}{identity}{log}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_notes() {
        let note = |called: &str| {
            let mut d = Diagnostic::new(Severity::Note, "MathML statistic");
            d.facts.push(("called".to_owned(), called.to_owned()));
            is_document_note(&d)
        };
        assert!(note("typeout"));
        // From a hook at \end{document}, through the robust \end.
        assert!(!note("end "));
        assert!(!note("begin"));
        assert!(!note("@xfloat"));
    }

    #[test]
    fn document_files() {
        let home = std::path::Path::new("/home/a/paper");
        assert!(is_document_file("main.tex", home));
        assert!(is_document_file("/home/a/paper/sec/intro.tex", home));
        assert!(!is_document_file(
            "/usr/share/texlive/texmf-dist/tex/latex/base/article.cls",
            home
        ));
        // The browser version: the project at the root, the tree in it.
        let root = std::path::Path::new("/");
        assert!(is_document_file("/main.tex", root));
        assert!(!is_document_file(
            "/texlive/texmf-dist/tex/latex/amsmath/amsmath.sty",
            root
        ));
    }

    #[test]
    fn markers() {
        assert_eq!(marker("Some text \\foo bar", 14), (10, 4));
        assert_eq!(marker("x $a^", 5), (4, 1));
        assert_eq!(marker("", 0), (0, 1));
    }

    #[test]
    fn rendering_without_color() {
        let mut d = Diagnostic::new(Severity::Error, "Undefined control sequence \\foo");
        d.file = Some("./f.tex".into());
        d.line = Some(12);
        d.source = Some("Some text \\foo bar".into());
        d.column = Some(14);
        d.help = vec!["did you mean \\fo?".into()];
        let mut out = Vec::new();
        write_one(&mut out, &Style::plain(), &d);
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "error: Undefined control sequence \\foo\n  --> f.tex:12:11\n   |\n12 | Some \
             text \\foo bar\n   |           ^^^^\n  │ help: did you mean \\fo?\n\n"
        );
    }

    fn outcome<'a>(output: Option<&'a (String, u32, u64)>, kept: Option<&str>) -> Outcome<'a> {
        Outcome {
            output,
            also: None,
            kept: kept.map(str::to_owned),
            dir: ".".to_owned(),
            log: "l.log",
            seconds: 0.5,
            passes: 2,
            watch: None,
            checks: None,
            accessibility: None,
            identity: None,
            cancelled: false,
            up_to_date: false,
        }
    }

    #[test]
    fn summary_lines() {
        let s = Style::plain();
        let pdf = ("d.pdf".to_owned(), 3, 4000);
        let line = |o: &Outcome, e, w, fancy| summary_line(&s, o, [e, w, 0], fancy);
        assert_eq!(
            line(&outcome(Some(&pdf), None), 0, 0, false),
            "retex: wrote d.pdf (3 pages, 4 KB) in 0.50 s, 2 passes"
        );
        assert_eq!(
            line(&outcome(Some(&pdf), None), 0, 0, true),
            "✓ d.pdf · 3 pages · 4 KB · 0.50 s (2 passes)"
        );
        assert_eq!(
            line(&outcome(Some(&pdf), None), 1, 2, false),
            "retex: wrote d.pdf with 1 error and 2 warnings (3 pages, 4 KB) in 0.50 s, 2 passes; \
             log in l.log"
        );
        assert_eq!(
            line(&outcome(Some(&pdf), None), 0, 2, true),
            "✓ d.pdf · 3 pages · 4 KB · 0.50 s (2 passes) · 2 warnings · log l.log"
        );
        assert_eq!(
            line(&outcome(None, Some("d.pdf")), 1, 0, true),
            "✗ d.pdf not updated (the previous one is kept) · 0.50 s (2 passes) · 1 error · log l.log"
        );
        assert_eq!(
            line(&outcome(None, None), 1, 0, false),
            "retex: no PDF written with 1 error in 0.50 s, 2 passes; log in l.log"
        );
        // Bad boxes are not counted as warnings (#124).
        let boxes = |counts, fancy| summary_line(&s, &outcome(Some(&pdf), None), counts, fancy);
        assert_eq!(
            boxes([1, 2, 189], false),
            "retex: wrote d.pdf with 1 error, 2 warnings and 189 bad boxes (3 pages, 4 KB) in \
             0.50 s, 2 passes; log in l.log"
        );
        assert_eq!(
            boxes([0, 0, 1], false),
            "retex: wrote d.pdf with 1 bad box (3 pages, 4 KB) in 0.50 s, 2 passes; log in l.log"
        );
        assert_eq!(
            boxes([0, 4, 2], true),
            "✓ d.pdf · 3 pages · 4 KB · 0.50 s (2 passes) · 4 warnings, 2 bad boxes · log l.log"
        );
        // The PDF/X written next to the PDF.
        let mut both = outcome(Some(&pdf), None);
        both.also = Some(("d.pdf-x4.pdf".to_owned(), 9000));
        assert_eq!(
            line(&both, 0, 0, false),
            "retex: wrote d.pdf and d.pdf-x4.pdf (3 pages, 4 KB and 9 KB) in 0.50 s, 2 passes"
        );
        assert_eq!(
            line(&both, 0, 0, true),
            "✓ d.pdf · 3 pages · 4 KB · d.pdf-x4.pdf 9 KB · 0.50 s (2 passes)"
        );
        // A document the default mode runs in the pdfTeX identity.
        let mut pdftex = outcome(Some(&pdf), None);
        pdftex.identity = Some("\\pdfoutput=1, d.tex:1");
        assert_eq!(
            line(&pdftex, 0, 0, false),
            "retex: wrote d.pdf (3 pages, 4 KB) in 0.50 s, 2 passes, as pdflatex (\\pdfoutput=1, d.tex:1)"
        );
        assert_eq!(
            line(&pdftex, 0, 0, true),
            "✓ d.pdf · 3 pages · 4 KB · 0.50 s (2 passes) · as pdflatex (\\pdfoutput=1, d.tex:1)"
        );
    }

    #[test]
    fn many_errors_are_cut_short() {
        let ds: Vec<Diagnostic> = (1..=25)
            .map(|i| {
                let mut d = Diagnostic::new(Severity::Error, format!("e{i}"));
                d.file = Some("./f.tex".into());
                d.line = Some(i);
                d
            })
            .collect();
        let refs: Vec<&Diagnostic> = ds.iter().collect();
        let mut out = Vec::new();
        write_some(&mut out, &Style::plain(), &refs, "error");
        let out = String::from_utf8(out).unwrap();
        assert_eq!(out.matches("  --> f.tex:").count(), 10, "{out}");
        assert!(out.contains("\nerror: e11  f.tex:11\n"), "{out}");
        assert!(out.contains("\nerror: e20  f.tex:20\n"), "{out}");
        assert!(!out.contains("e21"), "{out}");
        assert!(
            out.contains("… and 5 more errors (--verbose shows them all, in full)"),
            "{out}"
        );
    }

    #[test]
    fn short_form() {
        let mut d = Diagnostic::new(Severity::Error, "undefined command \\textbff");
        d.file = Some("./f.tex".into());
        d.line = Some(5);
        d.source = Some("Some \\textbff{bold}".into());
        d.column = Some(13);
        d.help = vec!["did you mean \\textbf?".into()];
        let mut out = Vec::new();
        write_short(&mut out, &Style::plain(), &d, "error");
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "f.tex:5:6: error: undefined command \\textbff (did you mean \\textbf?)\n"
        );
        let mut w = Diagnostic::new(Severity::Warning, "no PDF");
        w.origin = Some("BibTeX".into());
        let mut out = Vec::new();
        write_short(&mut out, &Style::plain(), &w, "warning");
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "retex: warning (BibTeX): no PDF\n"
        );
    }

    #[test]
    fn watch_builds() {
        let s = Style::plain();
        let w = WatchBuild {
            document: "doc.tex".into(),
            changed: Some("doc.tex".into()),
            resumed: Some("from page 3".into()),
            restarted: false,
            previous_errors: Some(1),
        };
        let mut out = Vec::new();
        watch_header(&mut out, &s, &w, false);
        let head = String::from_utf8(out).unwrap();
        assert!(head.starts_with("-- "), "{head}");
        assert!(head.contains(" doc.tex changed ---"), "{head}");
        let pdf = ("doc.pdf".to_owned(), 8, 9000);
        let mut o = outcome(Some(&pdf), None);
        o.passes = 1;
        o.watch = Some(w);
        let line = summary_line(&s, &o, [0; 3], true);
        assert!(
            line.ends_with(" doc.pdf · 8 pages · 9 KB · 0.50 s (from page 3) · fixed 1 error"),
            "{line}"
        );
        let line = summary_line(&s, &o, [0; 3], false);
        assert_eq!(
            line,
            "retex: wrote doc.pdf (8 pages, 9 KB) in 0.50 s, 1 pass, resumed from page 3, \
             fixing 1 error"
        );
    }

    #[test]
    fn long_lines_are_cut_around_the_marker() {
        let line = format!("{}\\foo{}", "a".repeat(100), "b".repeat(100));
        let (cut, start) = fit_line(&line, 100, 40);
        assert_eq!(cut.chars().count(), 40, "{cut}");
        assert!(cut.starts_with('…') && cut.ends_with('…'), "{cut}");
        assert_eq!(cut.chars().skip(start).take(4).collect::<String>(), "\\foo");
        assert_eq!(fit_line("short", 2, 40), ("short".to_owned(), 2));
    }
}
