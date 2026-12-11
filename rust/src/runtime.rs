//! What `std` would normally provide, for the lean (`no_std`) build: a global allocator on top of
//! libc and a panic handler that aborts. Nothing here should ever run in practice: the code does
//! not panic, and an allocation failure is fatal either way.

use core::alloc::{GlobalAlloc, Layout};
use core::ffi::c_void;

// SAFETY: these are the C library's own declarations, with matching Rust types.
unsafe extern "C" {
    fn malloc(size: usize) -> *mut c_void;
    fn realloc(ptr: *mut c_void, size: usize) -> *mut c_void;
    fn free(ptr: *mut c_void);
    fn posix_memalign(out: *mut *mut c_void, align: usize, size: usize) -> i32;
    /// No preconditions, so it can be declared safe to call.
    safe fn abort() -> !;
}

/// `malloc` aligns to at least this on every Android ABI; stricter requests use `posix_memalign`.
const MALLOC_ALIGN: usize = 8;

struct LibcAlloc;

// SAFETY: memory comes from the C allocator with at least the requested alignment (plain
// `malloc` only when that already guarantees it), and is returned to it with `free`.
unsafe impl GlobalAlloc for LibcAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if layout.align() <= MALLOC_ALIGN {
            // SAFETY: any size is fine for malloc; null signals failure, as GlobalAlloc expects.
            unsafe { malloc(layout.size()) }.cast()
        } else {
            let mut out = core::ptr::null_mut();
            // SAFETY: `out` is a valid place to write to, and a `Layout` alignment is a power
            // of two; it is also above 8, so a multiple of `size_of::<*mut c_void>()`.
            if unsafe { posix_memalign(&mut out, layout.align(), layout.size()) } == 0 {
                out.cast()
            } else {
                core::ptr::null_mut()
            }
        }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, _layout: Layout) {
        // SAFETY: `ptr` came from `alloc` or `realloc` above (GlobalAlloc contract), so from
        // malloc, realloc or posix_memalign, all of which `free` accepts.
        unsafe { free(ptr.cast()) };
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if layout.align() <= MALLOC_ALIGN {
            // SAFETY: `ptr` is a live C allocation (GlobalAlloc contract) and the alignment
            // needed is one realloc already guarantees.
            return unsafe { realloc(ptr.cast(), new_size) }.cast();
        }
        // SAFETY: the GlobalAlloc contract guarantees `new_size`, rounded up to the alignment,
        // does not overflow `isize`; the alignment comes from a valid `Layout`.
        let new_layout = unsafe { Layout::from_size_align_unchecked(new_size, layout.align()) };
        // SAFETY: `new_size` is non-zero (GlobalAlloc contract).
        let new = unsafe { self.alloc(new_layout) };
        if !new.is_null() {
            // SAFETY: both blocks are live, distinct, and at least `min(old, new)` bytes long;
            // the old block is freed once and never used again.
            unsafe {
                core::ptr::copy_nonoverlapping(ptr, new, core::cmp::min(layout.size(), new_size));
                self.dealloc(ptr, layout);
            }
        }
        new
    }
}

#[global_allocator]
static ALLOCATOR: LibcAlloc = LibcAlloc;

#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    abort()
}

/// Referenced by precompiled `core`/`alloc` code that was built with unwinding. It is never
/// called because the whole library is built with `panic = "abort"`.
#[unsafe(no_mangle)]
pub extern "C" fn rust_eh_personality() {}
