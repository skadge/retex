//! The progress line of the default output mode on a terminal: a spinner,
//! the pass and the pages shipped so far, redrawn in place on stderr by a
//! thread of its own.
//!
//! Preamble snapshots fork the process, which needs the engine's thread
//! to be the only one working: [`suspend`] stops the spinner's thread
//! before the fork, [`resume`] starts it again in the pass that continues.
//! Anything else written to stderr clears the line first ([`clear`]).
//!
//! While TeX Live packages are downloaded, a second line under it names
//! the package ([`downloading`]); at the end of the build, or before the
//! process forks, one line sums the downloads up ([`sum_up`]).
//!
//! With `--message-format=json`, the same progress goes to stdout as
//! `progress` records instead (the browser editor shows them): at each
//! pass, page and step between passes, and for the files read, at most
//! every 100 ms.

use std::io::Write;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The progress line's state.
struct Line {
    /// Whether the line is drawn at all (stderr is a terminal, default
    /// output mode).
    enabled: bool,
    /// While other output (a terminal prompt) is on the screen.
    paused: bool,
    /// The document built.
    document: String,
    /// The pass, from 1.
    pass: u32,
    /// Why this pass runs (the files that changed), or what happens
    /// between passes.
    reason: String,
    /// Pages shipped in this pass.
    pages: u32,
    /// The pages of the previous pass or build, if any.
    expected: u32,
    /// Whether progress is shown in the terminal's tab.
    taskbar: bool,
    /// When the build started.
    started: Option<Instant>,
    /// Whether the line is on the screen.
    visible: bool,
    /// The spinner frame.
    frame: usize,
    /// The file read last (its name), while no page is shipped yet.
    file: String,
    /// When the last `progress` record was written.
    recorded: Option<Instant>,
    /// The packages downloaded since the line was last cleared.
    downloads: Option<Downloads>,
    /// The lines on the screen: 2 with the download line.
    rows: u8,
}

/// Downloads shown under the progress line.
struct Downloads {
    /// The repository.
    from: String,
    /// The package downloaded now, or the last one.
    current: String,
    /// Whether a download is going on.
    active: bool,
    /// Packages downloaded.
    count: u32,
    /// Their size.
    bytes: u64,
    /// The package database downloaded (`the package database of TeX
    /// Live 2026`), if any.
    database: Option<String>,
}

static LINE: Mutex<Line> = Mutex::new(Line {
    enabled: false,
    paused: false,
    document: String::new(),
    pass: 1,
    reason: String::new(),
    pages: 0,
    expected: 0,
    taskbar: false,
    started: None,
    visible: false,
    frame: 0,
    file: String::new(),
    recorded: None,
    downloads: None,
    rows: 1,
});

/// The spinner's thread, while it runs, and the process that started it
/// (a forked process inherits the handle but not the thread).
static THREAD: Mutex<Option<(u32, std::thread::JoinHandle<()>)>> = Mutex::new(None);

/// Tells the spinner's thread to stop.
static STOP: AtomicBool = AtomicBool::new(false);

const FRAMES: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

/// The frames on a terminal without Unicode.
const ASCII_FRAMES: &[&str] = &["|", "/", "-", "\\"];

/// The redraw interval.
const TICK: Duration = Duration::from_millis(80);

/// Forgets the last build's pass, pages and file, before a library build
/// (the line is the process's, and a library may run several builds).
pub fn reset_build() {
    let mut l = line();
    l.pass = 1;
    l.reason.clear();
    l.pages = 0;
    l.expected = 0;
    l.file.clear();
    l.recorded = None;
}

fn line() -> std::sync::MutexGuard<'static, Line> {
    LINE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Names the document in the line.
pub fn set_document(name: &str) {
    line().document = name.to_owned();
}

/// Turns the progress line on if stderr is a terminal (and not `-q`), for
/// a new build.
pub fn enable() {
    {
        let mut l = line();
        l.enabled = crate::console::interactive() && !crate::report::config().quiet;
        l.started = Some(Instant::now());
    }
    resume();
}

/// A new pass begins, for `reason` (empty for the first).
pub fn start_pass(pass: u32, reason: &str) {
    let mut l = line();
    l.pass = pass;
    l.reason = reason.to_owned();
    l.pages = 0;
    l.paused = false;
    l.file.clear();
    record(&mut l, true);
}

/// The pages expected in this pass: those of the previous pass or build
/// (`page 7 of 12`).
pub fn expect_pages(pages: u32) {
    line().expected = pages;
}

/// Shows what happens between passes (`running bibtex`).
pub fn note(what: &str) {
    let mut l = line();
    l.reason = what.to_owned();
    record(&mut l, true);
}

/// `pages` were shipped so far in this pass; the engine is working again
/// (after a terminal prompt).
pub fn set_pages(pages: u32) {
    let mut l = line();
    let shipped = pages != l.pages;
    l.pages = pages;
    l.paused = false;
    if shipped {
        l.file.clear();
    }
    record(&mut l, shipped);
}

/// The engine opened `file` (shown in the `progress` records until the
/// first page).
pub fn reading(file: &std::path::Path) {
    let mut l = line();
    if l.pages == 0 {
        l.file = file
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        record(&mut l, false);
    }
}

/// With `--message-format=json`: writes a `progress` record, if `now` or
/// if the last one is 100 ms old.
fn record(l: &mut Line, now: bool) {
    if crate::report::config().format != crate::report::Format::Json {
        return;
    }
    let due = l
        .recorded
        .is_none_or(|t| t.elapsed() >= Duration::from_millis(100));
    if !now && !due {
        return;
    }
    l.recorded = Some(Instant::now());
    let text = |s: &str| (!s.is_empty()).then(|| s.to_owned());
    crate::json::Object::new("progress")
        .num("pass", Some(f64::from(l.pass)))
        .num("pages", Some(f64::from(l.pages)))
        .num("expected", (l.expected > 0).then(|| f64::from(l.expected)))
        .opt_str("file", text(&l.file).as_deref())
        .opt_str("note", text(&l.reason).as_deref())
        .emit();
}

/// Clears the line before other output on stderr; with `pause`, it stays
/// off until the engine makes progress again.
pub fn clear_and(pause: bool) {
    let mut l = line();
    if l.visible {
        let mut err = std::io::stderr().lock();
        erase(&mut l, &mut err);
        let _ = err.flush();
    }
    l.paused |= pause;
}

/// Erases the lines on the screen, leaving the cursor where the first
/// one began.
fn erase(l: &mut Line, err: &mut impl Write) {
    let _ = write!(err, "\r\x1b[2K");
    for _ in 1..l.rows {
        let _ = write!(err, "\x1b[1A\x1b[2K");
    }
    l.rows = 1;
    l.visible = false;
}

/// Replaces the download line by one that stays: `retex: downloaded 12
/// TeX Live packages (4.3 MB) from …`. At the end of the build, and
/// before the process forks (the next pass downloads on its own).
pub fn sum_up() {
    let mut l = line();
    clear_with(&mut l);
}

fn sum_up_downloads(l: &mut Line) {
    let Some(d) = l.downloads.take() else { return };
    // A later sum (a forked pass inherits the flag) says "more".
    static SAID: AtomicBool = AtomicBool::new(false);
    let again = SAID.swap(true, Ordering::Relaxed);
    let more = if again { " more" } else { "" };
    let packages = match d.count {
        0 => String::new(),
        1 => format!(
            "1{more} TeX Live package ({})",
            crate::texlive::human_size(d.bytes)
        ),
        n => format!(
            "{n}{more} TeX Live packages ({})",
            crate::texlive::human_size(d.bytes)
        ),
    };
    let what = match (d.database, packages.is_empty()) {
        (Some(db), true) => db,
        (Some(db), false) => format!("{db} and {packages}"),
        (None, true) => return,
        (None, false) => packages,
    };
    let hint = if HINT.swap(true, Ordering::Relaxed) {
        ""
    } else {
        "; --offline never downloads packages"
    };
    eprintln!("retex: downloaded {what} from {}{hint}", d.from);
}

/// Whether the run said already that `--offline` never downloads.
static HINT: AtomicBool = AtomicBool::new(false);

/// The run said that `--offline` never downloads packages.
#[cfg_attr(not(feature = "download"), allow(dead_code))]
pub fn offline_hint_given() {
    HINT.store(true, Ordering::Relaxed);
}

/// A download of `what` (`lm (11.9 MB) for lmroman10-regular.otf`, or
/// `the package database of TeX Live 2026` with `package` false) from
/// `from` begins:
/// shown under the progress line. False if the line is off (then the
/// caller says it otherwise).
#[cfg_attr(not(feature = "download"), allow(dead_code))]
pub fn downloading(what: &str, package: bool, from: &str) -> bool {
    let mut l = line();
    if !l.enabled {
        return false;
    }
    l.paused = false;
    if l.downloads.as_ref().is_some_and(|d| d.from != from) {
        clear_with(&mut l);
    }
    let d = l.downloads.get_or_insert_with(|| Downloads {
        from: from.to_owned(),
        current: String::new(),
        active: false,
        count: 0,
        bytes: 0,
        database: None,
    });
    d.current = what.to_owned();
    d.active = true;
    if !package {
        d.database = Some(what.to_owned());
    }
    true
}

/// The download begun last ended, with `bytes` of a package (0 for the
/// database or a failed download).
#[cfg_attr(not(feature = "download"), allow(dead_code))]
pub fn downloaded(bytes: Option<u64>) {
    let mut l = line();
    if let Some(d) = l.downloads.as_mut() {
        d.active = false;
        if let Some(b) = bytes {
            d.count += 1;
            d.bytes += b;
        }
    }
}

/// [`clear`] with the line held.
fn clear_with(l: &mut Line) {
    if l.visible {
        let mut err = std::io::stderr().lock();
        erase(l, &mut err);
        let _ = err.flush();
    }
    sum_up_downloads(l);
}

/// Clears the line before other output on stderr.
pub fn clear() {
    clear_and(false);
}

/// Clears the line and keeps the spinner from drawing until the result is
/// dropped: for writing diagnostics. With `pause`, the line stays off
/// until the engine makes progress again (a terminal prompt follows).
pub fn hold(pause: bool) -> impl Drop {
    let mut l = line();
    // Cleared even if this process did not draw it: with preamble
    // snapshots, a forked pass draws the line and this one reports.
    if l.visible || l.enabled {
        let mut err = std::io::stderr().lock();
        erase(&mut l, &mut err);
        end_taskbar(&mut l, &mut err);
        let _ = err.flush();
    }
    l.paused |= pause;
    l
}

/// Stops the spinner's thread (before a fork), clearing the line and
/// summing the downloads up. Waits for the index of the fonts, read in a
/// thread too.
#[cfg_attr(not(unix), allow(dead_code))]
pub fn suspend() {
    retex_font::names::NameDatabase::finish_preparing();
    STOP.store(true, Ordering::Relaxed);
    let handle = THREAD.lock().unwrap_or_else(|e| e.into_inner()).take();
    match handle {
        Some((pid, h)) if pid == retex_kpath::process_id() => {
            let _ = h.join();
        }
        // Joining another process's thread fails (and panics).
        Some((_, h)) => std::mem::forget(h),
        None => {}
    }
    sum_up();
}

/// Starts the spinner's thread if the line is enabled and it does not run.
pub fn resume() {
    if !line().enabled {
        return;
    }
    let mut t = THREAD.lock().unwrap_or_else(|e| e.into_inner());
    if t.is_some() {
        return;
    }
    STOP.store(false, Ordering::Relaxed);
    *t = std::thread::Builder::new()
        .name("progress".to_owned())
        .spawn(|| {
            while !STOP.load(Ordering::Relaxed) {
                draw(&mut line());
                std::thread::sleep(TICK);
            }
        })
        .ok()
        .map(|h| (retex_kpath::process_id(), h));
}

fn draw(l: &mut Line) {
    if !l.enabled || l.paused {
        return;
    }
    l.frame = (l.frame + 1) % FRAMES.len();
    let secs = l.started.map_or(0.0, |s| s.elapsed().as_secs_f64());
    let pages = match (l.pages, l.expected) {
        (0, _) => String::new(),
        (n, e) if e >= n => format!(" · page {n} of {e}"),
        (1, _) => " · 1 page".to_owned(),
        (n, _) => format!(" · {n} pages"),
    };
    let reason = if l.reason.is_empty() {
        String::new()
    } else {
        format!(" ({})", l.reason)
    };
    let dot = if crate::console::unicode() { "·" } else { "-" };
    let document = if l.document.is_empty() {
        String::new()
    } else {
        format!("{} {dot} ", l.document)
    };
    let downloads = match &l.downloads {
        Some(d) if d.count > 0 => format!(
            " · {} package{} ({})",
            d.count,
            if d.count == 1 { "" } else { "s" },
            crate::texlive::human_size(d.bytes)
        ),
        _ => String::new(),
    };
    let text = format!(
        "{document}pass {}{reason}{pages}{downloads} {dot} {secs:.1} s",
        l.pass
    )
    .replace(" · ", &format!(" {dot} "));
    // One line, or `\r` would not go back to its start: the spinner, a
    // space and the text in one column less than the window (asked again
    // at each redraw, so the line follows a resized window).
    let width = crate::console::width().unwrap_or(80);
    let text: String = text.chars().take(width.saturating_sub(3)).collect();
    let frame = if crate::console::unicode() {
        FRAMES[l.frame]
    } else {
        ASCII_FRAMES[l.frame % ASCII_FRAMES.len()]
    };
    let spinner = if crate::console::color() {
        format!("\x1b[1;36m{frame}\x1b[0m")
    } else {
        frame.to_owned()
    };
    // The tab or taskbar shows progress once a build takes a while:
    // the fraction of the pages when it is known.
    let taskbar = if crate::console::taskbar() && secs > 0.5 {
        l.taskbar = true;
        crate::console::taskbar_shown(true);
        match (l.pages, l.expected) {
            (n, e) if e > 0 && e >= n => format!("\x1b]9;4;1;{}\x1b\\", n * 100 / e),
            _ => "\x1b]9;4;3;\x1b\\".to_owned(),
        }
    } else {
        String::new()
    };
    // Under it, the package downloaded now (or last).
    let below = l.downloads.as_ref().map(|d| {
        let what = if d.active {
            "downloading"
        } else {
            "downloaded"
        };
        let text = format!("  {what} {}", d.current);
        text.chars()
            .take(width.saturating_sub(1))
            .collect::<String>()
    });
    let mut err = std::io::stderr().lock();
    // Back to the start of the first line.
    if l.visible && l.rows == 2 {
        let _ = write!(err, "\x1b[1A");
    }
    let _ = write!(err, "\r\x1b[2K{spinner} {text}");
    match below {
        Some(b) => {
            let _ = write!(err, "\n\x1b[2K{b}");
            l.rows = 2;
        }
        None if l.rows == 2 => {
            // The download line went: erase it, back up.
            let _ = write!(err, "\n\x1b[2K\x1b[1A");
            let _ = write!(err, "\r\x1b[2K{spinner} {text}");
            l.rows = 1;
        }
        None => {}
    }
    let _ = write!(err, "{taskbar}");
    let _ = err.flush();
    l.visible = true;
}

/// Ends the progress shown in the tab, if any.
fn end_taskbar(l: &mut Line, err: &mut impl Write) {
    if l.taskbar {
        let _ = write!(err, "{}", crate::console::TASKBAR_END);
        l.taskbar = false;
        crate::console::taskbar_shown(false);
    }
}
