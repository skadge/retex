//! What the terminal on stderr can take: escape sequences, colours, its
//! width.
//!
//! Windows consoles interpret escape sequences only once a program turns
//! on their "virtual terminal processing"; if that fails (an old console),
//! retex writes none.
//!
//! Colours follow the usual conventions: only when stderr is a terminal
//! whose `TERM` is not `dumb`; never with `NO_COLOR` set to a non-empty
//! value (<https://no-color.org>); always with `CLICOLOR_FORCE` set to a
//! value other than `0`, even into a pipe (`retex doc.tex 2>&1 | less -R`).
//! `--color=always|never` overrides them.

#![allow(unsafe_code)] // audited: see ARCHITECTURE.md

use std::io::IsTerminal;
use std::sync::OnceLock;

/// Whether escape sequences may be written to the terminal.
pub fn escapes() -> bool {
    static OK: OnceLock<bool> = OnceLock::new();
    *OK.get_or_init(enable)
}

/// Whether stderr is a terminal that can redraw a line in place (the
/// progress line): escape sequences work and `TERM` is not `dumb`.
pub fn interactive() -> bool {
    std::io::stderr().is_terminal() && !dumb(std::env::var("TERM").ok().as_deref()) && escapes()
}

/// `--color`: when to colour the output.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColorChoice {
    /// On a terminal, as the environment allows (the default).
    #[default]
    Auto,
    /// Always, even into a pipe.
    Always,
    /// Never.
    Never,
}

static CHOICE: OnceLock<ColorChoice> = OnceLock::new();

/// Sets `--color`'s choice, before anything is written.
pub fn set_color_choice(choice: ColorChoice) {
    let _ = CHOICE.set(choice);
}

/// Whether output to a stream that is a terminal or not (`terminal`) is
/// coloured.
fn color_on(terminal: bool) -> bool {
    match CHOICE.get().copied().unwrap_or_default() {
        ColorChoice::Always => escapes(),
        ColorChoice::Never => false,
        ColorChoice::Auto => {
            let var = |name| std::env::var(name).ok();
            color_policy(
                var("NO_COLOR").as_deref(),
                var("CLICOLOR_FORCE").as_deref(),
                var("TERM").as_deref(),
                terminal,
            ) && escapes()
        }
    }
}

/// Whether diagnostics on stderr are coloured.
pub fn color() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| color_on(std::io::stderr().is_terminal()))
}

/// Whether what is written to stdout (the reports of `retex profile` and
/// `retex explain`) is coloured.
pub fn color_stdout() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| color_on(std::io::stdout().is_terminal()))
}

/// Whether the terminal takes Unicode symbols (`✓`, `│`, `·`): the
/// locale's character set is UTF-8 (`LC_ALL`, else `LC_CTYPE`, else
/// `LANG`), or the terminal is Windows Terminal. Otherwise retex writes
/// ASCII.
pub fn unicode() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let var = |name| std::env::var(name).ok().filter(|v: &String| !v.is_empty());
        let locale = var("LC_ALL")
            .or_else(|| var("LC_CTYPE"))
            .or_else(|| var("LANG"));
        utf8_locale(locale.as_deref()) || var("WT_SESSION").is_some()
    })
}

/// `--hyperlinks`: when to make locations and files clickable.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LinkChoice {
    /// On terminals known to support them (the default).
    #[default]
    Auto,
    /// Always.
    Always,
    /// Never.
    Never,
}

static LINKS: OnceLock<(LinkChoice, Option<String>)> = OnceLock::new();

/// Sets `--hyperlinks`' choice and `--hyperlink-format`'s value.
pub fn set_links(choice: LinkChoice, format: Option<String>) {
    let _ = LINKS.set((choice, format));
}

/// Whether messages on stderr carry hyperlinks (OSC 8): with colours on,
/// on a terminal known to support them. Terminals are supposed to ignore
/// unknown sequences, but some old ones print them. Not inside `screen`;
/// inside tmux (which needs `hyperlinks` in its `terminal-features`) only
/// with `--hyperlinks=always`.
pub fn hyperlinks() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| match LINKS.get().map_or(LinkChoice::Auto, |l| l.0) {
        LinkChoice::Always => escapes(),
        LinkChoice::Never => false,
        LinkChoice::Auto => {
            color()
                && interactive()
                && links_supported(&|name: &str| std::env::var(name).ok().filter(|v| !v.is_empty()))
        }
    })
}

/// Whether the terminal described by the environment (`var`) supports
/// OSC 8 hyperlinks.
fn links_supported(var: &dyn Fn(&str) -> Option<String>) -> bool {
    let term = var("TERM").unwrap_or_default();
    if term.starts_with("screen") || var("TMUX").is_some() {
        return false;
    }
    matches!(
        var("TERM_PROGRAM").as_deref(),
        Some("iTerm.app" | "WezTerm" | "vscode" | "ghostty")
    ) || var("WT_SESSION").is_some()
        || var("KONSOLE_VERSION").is_some()
        || var("VTE_VERSION")
            .and_then(|v| v.parse::<u32>().ok())
            .is_some_and(|v| v >= 5000)
        || matches!(term.as_str(), "xterm-kitty" | "alacritty" | "xterm-ghostty")
        || term.starts_with("foot")
}

/// `path` (absolute) as a `file:` URL's path: `/` separators, a leading
/// `/` before a Windows drive, other bytes than unreserved ones
/// percent-encoded.
fn url_path(path: &std::path::Path) -> String {
    let s = path.to_string_lossy().replace('\\', "/");
    let s = if s.starts_with('/') {
        s
    } else {
        format!("/{s}")
    };
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~:".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The URL for `file` at `line` and `column`, from `--hyperlink-format`
/// (or `RETEX_HYPERLINK_FORMAT`): a preset (`file`, the default; `vscode`,
/// `vscodium`, `cursor`, `textmate`, `macvim`, `kitty`) or a template with
/// `{path}`, `{line}`, `{column}` and `{host}`. A `file:` URL opens the
/// file with the system's handler (which ignores the line); the others
/// open it in an editor at the line.
pub fn file_url(file: &str, line: Option<u32>, column: Option<usize>) -> String {
    let abs = std::path::absolute(file).unwrap_or_else(|_| file.into());
    let format = LINKS
        .get()
        .and_then(|l| l.1.clone())
        .or_else(|| std::env::var("RETEX_HYPERLINK_FORMAT").ok())
        .unwrap_or_default();
    let template = match format.as_str() {
        "" | "file" => "file://{host}{path}",
        "vscode" => "vscode://file{path}:{line}:{column}",
        "vscodium" => "vscodium://file{path}:{line}:{column}",
        "cursor" => "cursor://file{path}:{line}:{column}",
        "textmate" => "txmt://open?url=file://{path}&line={line}&column={column}",
        "macvim" => "mvim://open?url=file://{path}&line={line}&column={column}",
        "kitty" => "file://{host}{path}#{line}",
        other => other,
    };
    let host = if template.contains("{host}") && template != "file://{host}{path}" {
        hostname()
    } else {
        String::new()
    };
    template
        .replace("{path}", &url_path(&abs))
        .replace("{line}", &line.unwrap_or(1).to_string())
        .replace("{column}", &column.unwrap_or(1).to_string())
        .replace("{host}", &host)
}

/// The machine's name, for `file:` URLs that name it (kitty checks it).
fn hostname() -> String {
    std::env::var("HOSTNAME")
        .ok()
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
        .map(|h| h.trim().to_owned())
        .unwrap_or_default()
}

/// `text` linking to `url` (OSC 8), if hyperlinks are on.
pub fn link(url: &str, text: &str) -> String {
    if hyperlinks() {
        format!("\x1b]8;;{url}\x1b\\{text}\x1b]8;;\x1b\\")
    } else {
        text.to_owned()
    }
}

/// `text` without the hyperlinks of [`link`], for a file.
pub fn without_links(text: &str) -> String {
    let mut parts = text.split("\x1b]8;;");
    let mut out = parts.next().unwrap_or_default().to_owned();
    for p in parts {
        out.push_str(p.split_once("\x1b\\").map_or(p, |(_, rest)| rest));
    }
    out
}

/// Whether progress is reported to the terminal's tab or taskbar (OSC
/// 9;4): on a terminal known to show it, not merely to accept it (iTerm2
/// and kitty turn OSC 9 into desktop notifications).
pub fn taskbar() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let var = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
        interactive()
            && (var("WT_SESSION").is_some()
                || var("ConEmuANSI").as_deref() == Some("ON")
                || matches!(var("TERM_PROGRAM").as_deref(), Some("ghostty" | "WezTerm")))
    })
}

/// The sequence that ends the progress shown in the tab or taskbar.
pub const TASKBAR_END: &str = "\x1b]9;4;0;\x1b\\";

/// The sequence that restores the window title saved before `--watch`
/// set it.
#[cfg(any(unix, windows))]
pub const TITLE_RESTORE: &str = "\x1b[23;0t";

/// What the terminal shows that Ctrl-C must reset: the progress line,
/// progress in the tab, the title.
static RESET_TASKBAR: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static RESET_TITLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Sets the window title (`--watch`), saving the previous one the first
/// time (xterm's title stack, which VTE terminals, kitty, WezTerm, foot
/// and iTerm2 keep; others ignore it); Ctrl-C restores it.
pub fn set_title(title: &str) {
    use std::io::Write;
    use std::sync::atomic::Ordering::Relaxed;
    let mut err = std::io::stderr().lock();
    if !RESET_TITLE.swap(true, Relaxed) {
        let _ = write!(err, "\x1b[22;0t");
    }
    let _ = write!(err, "\x1b]2;{}\x1b\\", ascii_if_needed(title));
    let _ = err.flush();
}

/// Records that the title was saved already, by the program that
/// restarted this one (`--watch`).
pub fn title_saved() {
    RESET_TITLE.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Notifies the user (`--notify`): OSC 9 where it is a desktop
/// notification (iTerm2, WezTerm, Ghostty, kitty), OSC 777 in foot,
/// otherwise the bell, which most terminals turn into an urgency hint.
pub fn notify(message: &str) {
    use std::io::Write;
    let var = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    let term = var("TERM").unwrap_or_default();
    let message = message.replace(['\x1b', '\x07', ';'], " ");
    let seq = if var("TMUX").is_some() || term.starts_with("screen") {
        "\x07".to_owned()
    } else if matches!(
        var("TERM_PROGRAM").as_deref(),
        Some("iTerm.app" | "WezTerm" | "ghostty")
    ) || term == "xterm-kitty"
    {
        format!("\x1b]9;{message}\x1b\\")
    } else if term.starts_with("foot") {
        format!("\x1b]777;notify;retex;{message}\x1b\\")
    } else {
        "\x07".to_owned()
    };
    let mut err = std::io::stderr().lock();
    let _ = write!(err, "{seq}");
    let _ = err.flush();
}

/// Records whether progress is shown in the tab (for Ctrl-C).
pub fn taskbar_shown(on: bool) {
    RESET_TASKBAR.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// The signal that interrupted the build (`SIGINT`, `SIGTERM`; on Windows
/// 2 for Ctrl-C), 0 if none.
static SIGNALLED: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

/// Whether a build runs: an interrupt outside one (`--watch` waiting for
/// a change) ends the process at once.
static BUILDING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Says whether a build runs, for the interrupt handler.
pub fn building(on: bool) {
    BUILDING.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Whether the interrupt handler resets the terminal (it is one).
static RESET_TERMINAL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Seconds an interrupted build has to stop and write its log before the
/// process ends without it (a long computation in Lua, which TeX's
/// interrupt checks do not see).
#[cfg(any(unix, windows))]
const GRACE: u32 = 3;

/// Makes `SIGINT` (Ctrl-C) and `SIGTERM` stop the build as a cancel does:
/// the pass ends with a fatal error at its next interrupt check and
/// writes its log, no further pass or tool runs, and the program then
/// ends as interrupted ([`end_if_interrupted`]). A second signal, or
/// [`GRACE`] seconds without the build stopping, ends the process at
/// once. On a terminal the progress line is erased first, the progress
/// in the tab ended and the title restored.
pub fn handle_interrupts() {
    RESET_TERMINAL.store(interactive(), std::sync::atomic::Ordering::Relaxed);
    install_handler();
}

/// After an interrupted build: ends the process as the signal does by
/// default (status 130 for Ctrl-C), now that the log is written.
pub fn end_if_interrupted() {
    let sig = SIGNALLED.load(std::sync::atomic::Ordering::Relaxed);
    if sig == 0 {
        return;
    }
    use std::io::Write;
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    end_by(sig);
}

/// Ends the process as signal `sig` does by default.
#[cfg(unix)]
fn end_by(sig: i32) -> ! {
    // SAFETY: back to the default action, which ends the process.
    unsafe {
        libc::signal(sig, libc::SIG_DFL);
        libc::raise(sig);
    }
    std::process::exit(128 + sig);
}

#[cfg(not(unix))]
fn end_by(sig: i32) -> ! {
    std::process::exit(128 + sig);
}

/// The bytes the interrupt handler writes.
#[cfg(any(unix, windows))]
fn reset_sequences(out: &mut dyn FnMut(&[u8])) {
    use std::sync::atomic::Ordering::Relaxed;
    if !RESET_TERMINAL.load(Relaxed) {
        return;
    }
    out(b"\r\x1b[2K");
    if RESET_TASKBAR.load(Relaxed) {
        out(TASKBAR_END.as_bytes());
    }
    if RESET_TITLE.load(Relaxed) {
        out(TITLE_RESTORE.as_bytes());
    }
}

#[cfg(unix)]
fn install_handler() {
    use std::sync::atomic::Ordering::Relaxed;
    extern "C" fn on_interrupt(sig: libc::c_int) {
        // Only async-signal-safe calls: write(2), alarm(2), signal(2),
        // raise(3), and lock-free atomics.
        reset_sequences(&mut |b| {
            // SAFETY: writing a static buffer to stderr.
            unsafe { libc::write(libc::STDERR_FILENO, b.as_ptr().cast(), b.len()) };
        });
        if BUILDING.load(Relaxed) && SIGNALLED.compare_exchange(0, sig, Relaxed, Relaxed).is_ok() {
            retex_engine::INTERRUPT.store(true, Relaxed);
            // SAFETY: alarm(2) is async-signal-safe.
            unsafe { libc::alarm(GRACE) };
        } else {
            // SAFETY: as in `end_by`.
            unsafe {
                libc::signal(sig, libc::SIG_DFL);
                libc::raise(sig);
            }
        }
    }
    extern "C" fn on_grace_over(_: libc::c_int) {
        let sig = SIGNALLED.load(Relaxed);
        if sig != 0 {
            // SAFETY: as in `end_by`.
            unsafe {
                libc::signal(sig, libc::SIG_DFL);
                libc::raise(sig);
            }
        }
    }
    // SAFETY: installs handlers that make only async-signal-safe calls.
    unsafe {
        let handler = on_interrupt as extern "C" fn(libc::c_int) as libc::sighandler_t;
        libc::signal(libc::SIGINT, handler);
        libc::signal(libc::SIGTERM, handler);
        libc::signal(
            libc::SIGALRM,
            on_grace_over as extern "C" fn(libc::c_int) as libc::sighandler_t,
        );
    }
}

#[cfg(windows)]
fn install_handler() {
    use std::sync::atomic::Ordering::Relaxed;
    use windows_sys::Win32::System::Console::{CTRL_C_EVENT, SetConsoleCtrlHandler};
    unsafe extern "system" fn on_interrupt(kind: u32) -> windows_sys::core::BOOL {
        if kind == CTRL_C_EVENT {
            use std::io::Write;
            let mut err = std::io::stderr();
            reset_sequences(&mut |b| {
                let _ = err.write_all(b);
            });
            let _ = err.flush();
            if BUILDING.load(Relaxed) && SIGNALLED.compare_exchange(0, 2, Relaxed, Relaxed).is_ok()
            {
                retex_engine::INTERRUPT.store(true, Relaxed);
                // The handler runs on a thread of its own: the build has
                // the grace period to stop, then the default handler ends
                // the process.
                std::thread::sleep(std::time::Duration::from_secs(GRACE.into()));
            }
        }
        // Not handled: the default handler ends the process.
        0
    }
    // SAFETY: registers a handler (run on a thread of its own) that only
    // writes to stderr, sets atomics and sleeps.
    unsafe { SetConsoleCtrlHandler(Some(on_interrupt), 1) };
}

#[cfg(not(any(unix, windows)))]
fn install_handler() {}

/// What stands for a symbol of retex's messages where Unicode is not
/// available.
fn ascii_symbol(c: char) -> Option<&'static str> {
    Some(match c {
        '│' => "|",
        '·' => "-",
        '…' => "...",
        '“' | '”' => "\"",
        '‘' | '’' => "'",
        '✓' => "ok",
        '✗' => "x",
        '␣' => " ",
        '—' => "--",
        '–' => "-",
        _ => return None,
    })
}

/// `text` with the symbols of retex's messages in ASCII (other
/// characters, such as those of the document's source, stay).
pub fn ascii(text: &str) -> std::borrow::Cow<'_, str> {
    if text.chars().all(|c| ascii_symbol(c).is_none()) {
        return std::borrow::Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match ascii_symbol(c) {
            Some(a) => out.push_str(a),
            None => out.push(c),
        }
    }
    std::borrow::Cow::Owned(out)
}

/// `text`, in ASCII if Unicode is not available.
pub fn ascii_if_needed(text: &str) -> std::borrow::Cow<'_, str> {
    if unicode() {
        std::borrow::Cow::Borrowed(text)
    } else {
        ascii(text)
    }
}

/// A stream for messages: where Unicode is not available ([`unicode`]),
/// their symbols are written in ASCII.
pub struct Text<W: std::io::Write>(pub W);

impl<W: std::io::Write> std::io::Write for Text<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if unicode() || buf.is_ascii() {
            return self.0.write(buf);
        }
        match std::str::from_utf8(buf) {
            Ok(s) => {
                self.0.write_all(ascii(s).as_bytes())?;
                Ok(buf.len())
            }
            Err(_) => self.0.write(buf),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

fn utf8_locale(locale: Option<&str>) -> bool {
    locale.is_some_and(|l| {
        let l = l.to_ascii_lowercase();
        l.contains("utf-8") || l.contains("utf8")
    })
}

fn dumb(term: Option<&str>) -> bool {
    term == Some("dumb")
}

/// The colour decision from the environment and whether stderr is a
/// terminal.
fn color_policy(
    no_color: Option<&str>,
    force: Option<&str>,
    term: Option<&str>,
    terminal: bool,
) -> bool {
    if no_color.is_some_and(|v| !v.is_empty()) {
        return false;
    }
    if force.is_some_and(|v| !v.is_empty() && v != "0") {
        return true;
    }
    terminal && !dumb(term)
}

/// The width of the terminal on stderr in columns: asked from the
/// terminal (so it follows the window as it is resized), else `COLUMNS`
/// (which shells set but usually do not export), else `None`.
pub fn width() -> Option<usize> {
    terminal_width().filter(|&w| w > 0).or_else(|| {
        std::env::var("COLUMNS")
            .ok()
            .and_then(|c| c.trim().parse().ok())
            .filter(|&w: &usize| w > 0)
    })
}

#[cfg(unix)]
fn terminal_width() -> Option<usize> {
    let mut size = libc::winsize {
        ws_row: 0,
        ws_col: 0,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // SAFETY: TIOCGWINSZ on this process's stderr writes one `winsize`
    // into the structure owned by this frame; on failure (not a terminal)
    // nothing is written.
    let ok = unsafe { libc::ioctl(libc::STDERR_FILENO, libc::TIOCGWINSZ, &mut size) } == 0;
    ok.then_some(usize::from(size.ws_col))
}

#[cfg(windows)]
fn terminal_width() -> Option<usize> {
    use windows_sys::Win32::System::Console::{
        CONSOLE_SCREEN_BUFFER_INFO, GetConsoleScreenBufferInfo, GetStdHandle, STD_ERROR_HANDLE,
    };
    // SAFETY: a plain call on this process's stderr handle, filling a
    // structure owned by this frame (zeroed: plain integers).
    unsafe {
        let mut info: CONSOLE_SCREEN_BUFFER_INFO = std::mem::zeroed();
        if GetConsoleScreenBufferInfo(GetStdHandle(STD_ERROR_HANDLE), &mut info) == 0 {
            return None;
        }
        let w = i32::from(info.srWindow.Right) - i32::from(info.srWindow.Left) + 1;
        usize::try_from(w).ok()
    }
}

#[cfg(not(any(unix, windows)))]
fn terminal_width() -> Option<usize> {
    None
}

#[cfg(windows)]
fn enable() -> bool {
    use windows_sys::Win32::System::Console::{
        ENABLE_VIRTUAL_TERMINAL_PROCESSING, GetConsoleMode, GetStdHandle, STD_ERROR_HANDLE,
        STD_OUTPUT_HANDLE, SetConsoleMode,
    };
    let mut ok = true;
    for which in [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        // SAFETY: plain calls on this process's standard handles, with a
        // mode variable owned by this frame.
        unsafe {
            let h = GetStdHandle(which);
            let mut mode = 0;
            if GetConsoleMode(h, &mut mode) != 0 {
                ok &= SetConsoleMode(h, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING) != 0;
            }
        }
    }
    ok
}

#[cfg(not(windows))]
fn enable() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_support() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(k, _)| *k == name)
                    .map(|(_, v)| (*v).to_owned())
            }
        };
        assert!(links_supported(&env(&[("TERM_PROGRAM", "WezTerm")])));
        assert!(links_supported(&env(&[("VTE_VERSION", "7600")])));
        assert!(!links_supported(&env(&[("VTE_VERSION", "4200")])));
        assert!(links_supported(&env(&[("TERM", "xterm-kitty")])));
        assert!(!links_supported(&env(&[("TERM", "xterm-256color")])));
        assert!(!links_supported(&env(&[
            ("TERM", "screen-256color"),
            ("WT_SESSION", "x")
        ])));
        assert!(!links_supported(&env(&[
            ("TMUX", "/tmp/t"),
            ("WT_SESSION", "x")
        ])));
    }

    #[test]
    fn url_paths() {
        assert_eq!(
            url_path(std::path::Path::new("/home/a b/thesis#1.tex")),
            "/home/a%20b/thesis%231.tex"
        );
        assert_eq!(
            url_path(std::path::Path::new("C:\\Users\\x.tex")),
            "/C:/Users/x.tex"
        );
    }

    #[test]
    fn ascii_symbols() {
        assert_eq!(ascii("  │ the line: “café…”"), "  | the line: \"café...\"");
        assert_eq!(ascii("plain"), "plain");
    }

    #[test]
    fn locales() {
        assert!(utf8_locale(Some("en_GB.UTF-8")));
        assert!(utf8_locale(Some("C.utf8")));
        assert!(!utf8_locale(Some("C")));
        assert!(!utf8_locale(Some("fr_FR.ISO-8859-1")));
        assert!(!utf8_locale(None));
    }

    #[test]
    fn colors() {
        // A terminal: colours, unless TERM=dumb or NO_COLOR.
        assert!(color_policy(None, None, Some("xterm-256color"), true));
        assert!(color_policy(None, None, None, true));
        assert!(!color_policy(None, None, Some("dumb"), true));
        assert!(!color_policy(Some("1"), None, None, true));
        // An empty NO_COLOR does not count (no-color.org).
        assert!(color_policy(Some(""), None, None, true));
        // A pipe: none, unless forced; NO_COLOR wins.
        assert!(!color_policy(None, None, None, false));
        assert!(color_policy(None, Some("1"), None, false));
        assert!(!color_policy(None, Some("0"), None, false));
        assert!(!color_policy(Some("1"), Some("1"), None, false));
    }
}
