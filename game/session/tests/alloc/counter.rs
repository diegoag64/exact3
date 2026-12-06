use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct Counting;
// Counted a thread: tests in this binary run on parallel threads, and one test's
// interval must not see another's allocations.
thread_local! {
    static ENABLED: Cell<bool> = const { Cell::new(false) };
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
    static BYTES: Cell<usize> = const { Cell::new(0) };
}

fn count(bytes: usize) {
    // `try_with`: an allocation while a thread's locals are torn down is not counted.
    let _ = ENABLED.try_with(|on| {
        if on.get() {
            let _ = ALLOCATIONS.try_with(|n| n.set(n.get() + 1));
            let _ = BYTES.try_with(|n| n.set(n.get() + bytes));
        }
    });
}

// The system allocator remains the allocator; the wrapper only counts calls while
// a test has enabled its interval.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        // SAFETY: `layout` is passed unchanged to the system allocator.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        // SAFETY: the pointer and layout came from the system allocator above.
        unsafe { System.dealloc(pointer, layout) }
    }
    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count(size);
        // SAFETY: the pointer and layout came from the system allocator above.
        unsafe { System.realloc(pointer, layout, size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

pub fn measure<T>(run: impl FnOnce() -> T) -> (T, usize) {
    let (result, (calls, _)) = measure_with_bytes(run);
    (result, calls)
}

pub fn measure_with_bytes<T>(run: impl FnOnce() -> T) -> (T, (usize, usize)) {
    ALLOCATIONS.with(|count| count.set(0));
    BYTES.with(|count| count.set(0));
    ENABLED.with(|counting| counting.set(true));
    let result = run();
    ENABLED.with(|counting| counting.set(false));
    (result, (ALLOCATIONS.with(Cell::get), BYTES.with(Cell::get)))
}
