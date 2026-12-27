//! The global memory allocator: mimalloc, through its plain entry points.
//!
//! TeX allocates and frees many small objects (macro arguments, token
//! lists, nodes). mimalloc's plain functions (`mi_malloc`, `mi_realloc`)
//! return blocks aligned for any type of up to 8 bytes; only larger
//! alignments go through the slower aligned variants.

#![allow(unsafe_code)] // audited: see ARCHITECTURE.md

use std::alloc::{GlobalAlloc, Layout};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use libmimalloc_sys as mi;

/// The largest alignment the plain mimalloc functions are relied on for.
const PLAIN_ALIGN: usize = 8;

/// mimalloc as the global allocator.
pub struct MiMalloc;

// SAFETY: every block comes from mimalloc with at least the requested size
// and alignment, and is freed or resized by mimalloc only.
unsafe impl GlobalAlloc for MiMalloc {
    #[inline]
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: plain allocation calls; see above.
        unsafe {
            if layout.align() <= PLAIN_ALIGN {
                mi::mi_malloc(layout.size()).cast()
            } else {
                mi::mi_malloc_aligned(layout.size(), layout.align()).cast()
            }
        }
    }

    #[inline]
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: as for `alloc`.
        unsafe {
            if layout.align() <= PLAIN_ALIGN {
                mi::mi_zalloc(layout.size()).cast()
            } else {
                mi::mi_zalloc_aligned(layout.size(), layout.align()).cast()
            }
        }
    }

    #[inline]
    unsafe fn dealloc(&self, ptr: *mut u8, _layout: Layout) {
        // SAFETY: `ptr` was allocated by this allocator.
        unsafe { mi::mi_free(ptr.cast()) }
    }

    #[inline]
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: `ptr` was allocated by this allocator with `layout`.
        unsafe {
            if layout.align() <= PLAIN_ALIGN {
                mi::mi_realloc(ptr.cast(), new_size).cast()
            } else {
                mi::mi_realloc_aligned(ptr.cast(), new_size, layout.align()).cast()
            }
        }
    }
}

/// Whether the process is the `retex` program, whose memory settings are
/// its own ([`watch_huge_pages`]).
static WATCHED: AtomicBool = AtomicBool::new(false);

/// Called when the program starts, not by the library: the setting
/// changed by [`limit_huge_pages`] is one of the whole process.
pub(crate) fn watch_huge_pages() {
    WATCHED.store(true, Relaxed);
}

/// The engine's `memory_hook`.
pub(crate) fn memory_hook() -> Option<fn()> {
    (cfg!(target_os = "linux") && WATCHED.load(Relaxed)).then_some(limit_huge_pages as fn())
}

/// Turns transparent huge pages off for the process once they cost more
/// than they save. mimalloc asks for them, and builds of small documents
/// are 5 to 10% faster with them. When the machine's free memory is
/// fragmented, the kernel first tries to make a huge page by moving
/// others, which took 0.9 to 1.5 s for each gigabyte against 0.27 s with
/// pages of 4 KB: a third of the time of a Japanese document with many
/// fonts. The time spent in the kernel, for the memory the process has,
/// tells the two cases apart.
fn limit_huge_pages() {
    #[cfg(target_os = "linux")]
    {
        /// Time in the kernel below which nothing is done.
        const LEAST_MS: i64 = 250;
        /// The most time in the kernel for each gigabyte of memory.
        const MS_PER_GIB: i64 = 500;
        if !WATCHED.load(Relaxed) {
            return;
        }
        // SAFETY: `getrusage` fills the structure, of this frame, for
        // which all zeros is a valid value.
        let usage = unsafe {
            let mut usage: libc::rusage = std::mem::zeroed();
            if libc::getrusage(libc::RUSAGE_SELF, &raw mut usage) != 0 {
                return;
            }
            usage
        };
        let kernel = usage.ru_stime.tv_sec * 1000 + usage.ru_stime.tv_usec / 1000;
        let limit = usage.ru_maxrss.saturating_mul(MS_PER_GIB) >> 20;
        if kernel > LEAST_MS.max(limit) {
            WATCHED.store(false, Relaxed);
            // SAFETY: a setting of the process, without pointers; memory
            // it already has stays as it is.
            unsafe {
                libc::prctl(libc::PR_SET_THP_DISABLE, 1, 0, 0, 0);
            }
            retex_engine::timing::mark("huge pages turned off");
        }
    }
}
