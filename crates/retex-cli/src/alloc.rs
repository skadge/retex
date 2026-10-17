//! The global memory allocator: mimalloc, through its plain entry points.
//!
//! TeX allocates and frees many small objects (macro arguments, token
//! lists, nodes). mimalloc's plain functions (`mi_malloc`, `mi_realloc`)
//! return blocks aligned for any type of up to 8 bytes; only larger
//! alignments go through the slower aligned variants.

#![allow(unsafe_code)] // audited: see ARCHITECTURE.md

use std::alloc::{GlobalAlloc, Layout};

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
