//! The `retex` command-line program (the driver is the library's, see
//! [`retex::cli_main`]).

use std::process::ExitCode;

/// The memory allocator (see [`retex::alloc`]).
#[global_allocator]
static GLOBAL: retex::alloc::MiMalloc = retex::alloc::MiMalloc;

fn main() -> ExitCode {
    // A closed pipe on standard output (`retex --version | head -1`)
    // ends the program quietly, as other Unix programs do, instead of a
    // failed write reported as an internal error. Rust ignores SIGPIPE;
    // the program, not the library, sets it back to its default.
    #[cfg(unix)]
    #[allow(unsafe_code)] // audited: see ARCHITECTURE.md
    // SAFETY: `signal` with the default action, called before any
    // other thread exists.
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
    retex::cli_main()
}
