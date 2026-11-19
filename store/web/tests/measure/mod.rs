use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Default)]
pub(crate) struct Allocation {
    pub(crate) calls: usize,
    pub(crate) bytes: isize,
}

thread_local! {
    static ACTIVE: Cell<Option<(usize, Allocation)>> = const { Cell::new(None) };
    static REFUSED: Cell<usize> = const { Cell::new(usize::MAX) };
}

fn refused(size: usize) -> bool {
    REFUSED
        .try_with(|least| size >= least.get())
        .unwrap_or(false)
}

/// Runs the operation with every allocation of at least `least` bytes refused.
#[allow(dead_code)]
pub(crate) fn refusing<T>(least: usize, operation: impl FnOnce() -> T) -> T {
    REFUSED.set(least);
    let result = operation();
    REFUSED.set(usize::MAX);
    result
}

fn change(old: usize, new: usize) {
    let _ = ACTIVE.try_with(|active| {
        if let Some((minimum, mut count)) = active.get() {
            count.calls += usize::from(new > 0 && new >= minimum);
            count.bytes += new as isize - old as isize;
            active.set(Some((minimum, count)));
        }
    });
}

struct CountAllocations;

// No production target uses this allocator. Only the measured thread records work.
unsafe impl GlobalAlloc for CountAllocations {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if refused(layout.size()) {
            return std::ptr::null_mut();
        }
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            change(0, layout.size());
        }
        ptr
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if refused(layout.size()) {
            return std::ptr::null_mut();
        }
        let ptr = unsafe { System.alloc_zeroed(layout) };
        if !ptr.is_null() {
            change(0, layout.size());
        }
        ptr
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        if refused(size) {
            return std::ptr::null_mut();
        }
        let ptr = unsafe { System.realloc(ptr, layout, size) };
        if !ptr.is_null() {
            change(layout.size(), size);
        }
        ptr
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        change(layout.size(), 0);
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: CountAllocations = CountAllocations;

pub(crate) fn measured<T>(
    minimum: usize,
    operation: impl FnOnce() -> T,
) -> (T, Allocation, Duration) {
    let start = Instant::now();
    ACTIVE.set(Some((minimum, Allocation::default())));
    let result = operation();
    let (_, count) = ACTIVE.replace(None).unwrap();
    (result, count, start.elapsed())
}
