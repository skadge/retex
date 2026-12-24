//! Preamble snapshots fork the process (see `snapshot.rs`): where there
//! is no `fork` (Windows), there are none, and every pass runs
//! completely.

use crate::driver::Driver;
use crate::pass::PassResult;

/// A hook that does nothing: the first pass goes on as any other.
pub fn hook(_driver: Driver) -> retex_engine::snapshot::Hook {
    Box::new(|_| {})
}

/// No pass is resumed from a snapshot.
pub fn is_resumed() -> bool {
    false
}

/// Never called: no pass is resumed from a snapshot.
pub fn send_result(_result: &PassResult) -> ! {
    unreachable!("no snapshots on this platform")
}

/// See `snapshot.rs`; unused here.
pub static ENGINE_THREAD_PROCESS: std::sync::atomic::AtomicU32 =
    std::sync::atomic::AtomicU32::new(0);
