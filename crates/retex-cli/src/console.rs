//! Terminal escape sequences (colours, the progress line). Windows
//! consoles interpret them only once a program turns on their "virtual
//! terminal processing"; if that fails (an old console), retex writes
//! none.

#![allow(unsafe_code)] // audited: see ARCHITECTURE.md

use std::sync::OnceLock;

/// Whether escape sequences may be written to the terminal.
pub fn escapes() -> bool {
    static OK: OnceLock<bool> = OnceLock::new();
    *OK.get_or_init(enable)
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
