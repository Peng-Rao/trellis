//! Giving freed memory back to the operating system. One of the three places
//! in Trellis that use `unsafe`: a global allocator and the C library's
//! `malloc_trim` cannot be written or called without it, and no crate does
//! what these do (mimalloc, measured, kept freed pages counted against the
//! app unless configured through environment variables).
#![allow(unsafe_code)]

#[cfg(target_os = "macos")]
pub use large::Allocator;

/// Returns memory glibc keeps in its arenas after frees. Linux (glibc) only:
/// macOS maps big blocks directly (see `Allocator`), and Windows returns them
/// itself.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
pub fn trim() {
    unsafe extern "C" {
        fn malloc_trim(pad: usize) -> i32;
    }
    // SAFETY: malloc_trim takes no pointers and only releases free memory.
    unsafe { malloc_trim(0) };
}

/// On macOS, allocations of a megabyte or more come straight from the kernel
/// and go back to it when freed.
#[cfg(target_os = "macos")]
mod large {
    // The big allocations are rendered PDF pages (several megabytes each) and file
    // contents. macOS's allocator keeps large blocks it has freed in a cache, so
    // after a PDF tab closed, tens of megabytes stayed counted against Trellis in
    // Activity Monitor until the system ran short of memory, and asking it to
    // release them (`malloc_zone_pressure_relief`) returned nothing.

    use std::alloc::{GlobalAlloc, Layout, System};
    use std::ffi::c_void;

    /// Allocations this large or larger are mapped directly.
    const THRESHOLD: usize = 1 << 20;
    /// mmap's alignment: a page, at least 4 KiB (16 KiB on Apple silicon).
    const MAP_ALIGN: usize = 4096;

    const PROT_READ: i32 = 0x1;
    const PROT_WRITE: i32 = 0x2;
    const MAP_PRIVATE: i32 = 0x2;
    const MAP_ANON: i32 = 0x1000;

    unsafe extern "C" {
        fn mmap(
            addr: *mut c_void,
            len: usize,
            prot: i32,
            flags: i32,
            fd: i32,
            off: i64,
        ) -> *mut c_void;
        fn munmap(addr: *mut c_void, len: usize) -> i32;
    }

    pub struct Allocator;

    fn mapped(layout: Layout) -> bool {
        layout.size() >= THRESHOLD && layout.align() <= MAP_ALIGN
    }

    // SAFETY: small blocks go to `System` unchanged. Large ones are whole
    // anonymous mappings: page-aligned (so any `align` up to `MAP_ALIGN`),
    // zeroed, never shared, and unmapped with the length they were mapped at,
    // which `dealloc` and `realloc` get back from the same layout.
    unsafe impl GlobalAlloc for Allocator {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            if !mapped(layout) {
                // SAFETY: forwarded unchanged.
                return unsafe { System.alloc(layout) };
            }
            // SAFETY: an anonymous private mapping; no address hint, no file.
            let p = unsafe {
                mmap(
                    std::ptr::null_mut(),
                    layout.size(),
                    PROT_READ | PROT_WRITE,
                    MAP_PRIVATE | MAP_ANON,
                    -1,
                    0,
                )
            };
            if p as isize == -1 {
                std::ptr::null_mut()
            } else {
                p.cast()
            }
        }

        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            if mapped(layout) {
                // SAFETY: fresh anonymous mappings are already zeroed.
                unsafe { self.alloc(layout) }
            } else {
                // SAFETY: forwarded unchanged.
                unsafe { System.alloc_zeroed(layout) }
            }
        }

        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            if mapped(layout) {
                // SAFETY: `ptr` came from `mmap` with this length (same layout).
                unsafe { munmap(ptr.cast(), layout.size()) };
            } else {
                // SAFETY: forwarded unchanged.
                unsafe { System.dealloc(ptr, layout) }
            }
        }

        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            // SAFETY: the caller guarantees `new_size` with `layout.align()` is valid.
            let new_layout = unsafe { Layout::from_size_align_unchecked(new_size, layout.align()) };
            if !mapped(layout) && !mapped(new_layout) {
                // SAFETY: forwarded unchanged.
                return unsafe { System.realloc(ptr, layout, new_size) };
            }
            // Crossing the threshold, or resizing a mapping: move the bytes.
            // SAFETY: `new_layout` is valid as above.
            let new = unsafe { self.alloc(new_layout) };
            if !new.is_null() {
                // SAFETY: both blocks hold at least the smaller size and don't overlap.
                unsafe {
                    std::ptr::copy_nonoverlapping(ptr, new, layout.size().min(new_size));
                    self.dealloc(ptr, layout);
                }
            }
            new
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn small_and_large_blocks_round_trip() {
            let a = Allocator;
            for &(size, align) in &[(64, 8), (THRESHOLD - 1, 16), (THRESHOLD, 8), (5 << 20, 64)] {
                let layout = Layout::from_size_align(size, align).unwrap();
                // SAFETY: `layout` is non-zero-sized; the block is used within
                // its size and freed once with the same layout.
                unsafe {
                    let p = a.alloc_zeroed(layout);
                    assert!(!p.is_null());
                    assert_eq!(p as usize % align, 0);
                    assert!(std::slice::from_raw_parts(p, size).iter().all(|&b| b == 0));
                    p.write_bytes(7, size);
                    a.dealloc(p, layout);
                }
            }
        }

        #[test]
        fn realloc_across_the_threshold_keeps_the_bytes() {
            let a = Allocator;
            let small = Layout::from_size_align(1000, 8).unwrap();
            // SAFETY: each block is used within its current size and passed
            // on with the layout it was last given.
            unsafe {
                let p = a.alloc(small);
                for i in 0..1000 {
                    *p.add(i) = (i % 251) as u8;
                }
                // Grow into a mapping, grow the mapping, then shrink back below.
                let p = a.realloc(p, small, 2 * THRESHOLD);
                let big = Layout::from_size_align(2 * THRESHOLD, 8).unwrap();
                let p = a.realloc(p, big, 3 * THRESHOLD);
                let bigger = Layout::from_size_align(3 * THRESHOLD, 8).unwrap();
                let p = a.realloc(p, bigger, 500);
                for i in 0..500 {
                    assert_eq!(*p.add(i), (i % 251) as u8);
                }
                a.dealloc(p, Layout::from_size_align(500, 8).unwrap());
            }
        }

        #[test]
        fn a_vec_through_the_global_allocator() {
            // The app's own global allocator, through ordinary collections.
            let mut v: Vec<u8> = Vec::with_capacity(16);
            v.resize(4 << 20, 1);
            v.truncate(10);
            v.shrink_to_fit();
            assert_eq!(v, vec![1; 10]);
        }
    }
}
