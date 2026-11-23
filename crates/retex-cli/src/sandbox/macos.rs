//! The worker's sandbox on macOS: a Seatbelt profile set with
//! `sandbox_init(3)`, which confines the calling process and the
//! processes it starts afterwards.
//!
//! `sandbox_init` is declared in `<sandbox.h>` and exported by
//! `libsystem_sandbox`, part of `libSystem`, which every program links.
//! Apple marks it deprecated without a replacement for programs outside
//! the App Store's sandbox; with `flags` 0 it takes the text of a profile.

#![allow(unsafe_code)] // audited: see ARCHITECTURE.md

use std::ffi::{CStr, CString, c_char, c_int};

unsafe extern "C" {
    fn sandbox_init(profile: *const c_char, flags: u64, errorbuf: *mut *mut c_char) -> c_int;
    fn sandbox_free_error(errorbuf: *mut c_char);
}

/// Confines this process to the SBPL profile `profile`.
pub fn init(profile: &str) -> Result<(), String> {
    let text = CString::new(profile).map_err(|_| "Seatbelt: a NUL in the profile".to_owned())?;
    let mut error: *mut c_char = std::ptr::null_mut();
    // SAFETY: `text` is a NUL-terminated string that outlives the call;
    // `error` is a pointer the function sets to a string it allocated,
    // or leaves null.
    let status = unsafe { sandbox_init(text.as_ptr(), 0, &mut error) };
    if status == 0 {
        return Ok(());
    }
    let message = if error.is_null() {
        format!("status {status}")
    } else {
        // SAFETY: a NUL-terminated string from `sandbox_init`, read once
        // and then freed with the function the header names for it.
        unsafe {
            let m = CStr::from_ptr(error).to_string_lossy().into_owned();
            sandbox_free_error(error);
            m
        }
    };
    Err(format!("Seatbelt: {message}"))
}
