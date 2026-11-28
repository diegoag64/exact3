//! Requested allocator bytes for an isolated memory reading.
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

struct Counting;
pub(super) static LIVE: AtomicUsize = AtomicUsize::new(0);
pub(super) static PEAK: AtomicUsize = AtomicUsize::new(0);
fn add(n: usize) {
    let live = LIVE.fetch_add(n, Relaxed) + n;
    PEAK.fetch_max(live, Relaxed);
}
#[global_allocator]
static ALLOCATOR: Counting = Counting;
// SAFETY: forward each allocation, layout and pointer unchanged to System.
// Counters use only atomics and never allocate inside the allocator.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(l) };
        if !ptr.is_null() {
            add(l.size())
        }
        ptr
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc_zeroed(l) };
        if !ptr.is_null() {
            add(l.size())
        }
        ptr
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) };
        LIVE.fetch_sub(l.size(), Relaxed);
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        let ptr = unsafe { System.realloc(p, l, n) };
        if !ptr.is_null() {
            if n >= l.size() {
                add(n - l.size())
            } else {
                LIVE.fetch_sub(l.size() - n, Relaxed);
            }
        }
        ptr
    }
}
