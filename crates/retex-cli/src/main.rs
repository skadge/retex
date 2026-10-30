//! The `retex` command-line program (the driver is the library's, see
//! [`retex::cli_main`]).

use std::process::ExitCode;

/// The memory allocator (see [`retex::alloc`]).
#[global_allocator]
static GLOBAL: retex::alloc::MiMalloc = retex::alloc::MiMalloc;

fn main() -> ExitCode {
    retex::cli_main()
}
