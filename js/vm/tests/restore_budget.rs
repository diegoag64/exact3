//! One test per process so the counting allocator sees only this restore.
//! A restore refuses a shape name its budget cannot hold before it measures
//! or copies the name.
use exact_js_compile::compile_and_verify;
use exact_js_syntax::Mode;
use exact_js_vm::Realm;
use exact_js_vm_api::*;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

struct Counting;
static COUNTING: AtomicBool = AtomicBool::new(false);
static LARGEST: AtomicUsize = AtomicUsize::new(0);
#[global_allocator]
static ALLOCATOR: Counting = Counting;
// SAFETY: forward each allocation, layout and pointer unchanged to System.
// The counter uses only atomics and never allocates inside the allocator.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if COUNTING.load(Relaxed) {
            LARGEST.fetch_max(l.size(), Relaxed);
        }
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        if COUNTING.load(Relaxed) {
            LARGEST.fetch_max(n, Relaxed);
        }
        unsafe { System.realloc(p, l, n) }
    }
}

struct Local;
impl Host for Local {
    fn post(&mut self, _: RequestId, _: u32, _: Vec<HostArg>) {
        panic!("unexpected effect")
    }
    fn call_sync(&mut self, op: u32, _: Vec<HostArg>) -> Result<HostValue, String> {
        panic!("unexpected synchronous host operation {op}")
    }
}

/// An image holding a shape whose name is 8,192 bytes, restored with less
/// than 8 KiB of shape budget left for it, is refused for its shape budget with no allocation as
/// large as the name.
#[test]
fn a_shape_name_over_the_budget_is_refused_before_it_is_copied() {
    let source = "let kept = null;
export function main() {
    kept = {};
    kept['n'.repeat(8192)] = 1;
    return 'kept';
}";
    let (_, code) = compile_and_verify::<Realm>(source, Mode::Module, &Default::default()).unwrap();
    let mut realm = Realm::new(Default::default(), Default::default());
    realm.load(code).unwrap();
    match realm.start_call("main", &[], &[], &Shape::String, &mut Local) {
        CallOutcome::Settled(Ok(_)) => {}
        other => panic!("{other:?}"),
    }
    let image = Realm::encode_snapshot(&realm.snapshot().unwrap());
    let shape_cap = |heap_bytes: usize| {
        let limits = Limits {
            heap_bytes,
            ..Default::default()
        };
        Realm::from_checkpoint(&image, limits)
            .err()
            .is_some_and(|r| r.message.contains("shape cap"))
    };
    // The least heap limit whose shape budget holds every node: the long
    // name is the last node, so 100 bytes less leaves it under 8 KiB.
    let (mut low, mut high) = (0usize, 1 << 24);
    assert!(!shape_cap(high));
    while low + 1 < high {
        let middle = (low + high) / 2;
        if shape_cap(middle) {
            low = middle
        } else {
            high = middle
        }
    }
    let limits = Limits {
        heap_bytes: high - 100,
        ..Default::default()
    };
    COUNTING.store(true, Relaxed);
    let refusal = Realm::from_checkpoint(&image, limits).err();
    COUNTING.store(false, Relaxed);
    let largest = LARGEST.load(Relaxed);
    eprintln!(
        "every node fits at {high} bytes; at {} refused with {refusal:?}; largest allocation {largest} bytes",
        high - 100
    );
    assert!(
        refusal.is_some_and(|r| r.message.contains("shape cap")),
        "the restore is refused for its shape budget"
    );
    assert!(largest < 8192, "an allocation of {largest} bytes");
}
