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
