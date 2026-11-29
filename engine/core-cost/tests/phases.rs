//! Heap held by each engine at Notes' phase boundaries (LLP 1190 C9.2): the cold open, the
//! list's reply, the press to the detail, a typed character and Back, at 10 and 10,000
//! notes, on the current engine and on the core as its product links it. A counting
//! allocator over the platform's reads the bytes live at each boundary and the most live
//! since the one before; the host's applied scene is held on both and counted on both.
use exact_core_cost::drive::notes_phases;
use exact_core_cost::*;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

struct Counting;
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);
// Every block comes from the platform allocator; the counters only add and subtract.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(l) };
        if !p.is_null() {
            let live = LIVE.fetch_add(l.size(), Relaxed) + l.size();
            PEAK.fetch_max(live, Relaxed);
        }
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) };
        LIVE.fetch_sub(l.size(), Relaxed);
    }
}
#[global_allocator]
static COUNTING: Counting = Counting;

/// Each phase's bytes live at its end and most live during it, above `floor`.
fn phases<E: exact_engine_api::Engine>(
    make: impl FnOnce() -> E,
    n: usize,
) -> Vec<(String, usize, usize)> {
    let floor = LIVE.load(Relaxed);
    PEAK.store(floor, Relaxed);
    let mut out = vec![];
    notes_phases(make(), n, |phase, _| {
        let live = LIVE.load(Relaxed);
        out.push((phase.to_string(), live - floor, PEAK.load(Relaxed) - floor));
        PEAK.store(live, Relaxed);
    });
    out
}

/// The heap a note adds to the core after typing, from 10 to 10,000 notes, at most (LLP
/// 1190 C9.2). Before the turn's emptied scratch gave its capacity back, a list reply left
/// 12,688 bytes a note, which this refuses.
pub const CORE_BYTES_A_NOTE: usize = 9_500;

#[test]
#[ignore = "release heap readings by phase at 10 and 10,000 notes"]
fn notes_memory_by_phase() {
    assert!(!cfg!(debug_assertions), "read the heap in a release build");
    let bytes = product::notes::BYTES;
    let plan = decode(bytes);
    let mut held = vec![];
    for n in [10, 10_000] {
        let interim = phases(|| interim(bytes), n);
        let core = phases(|| product::notes::core(&plan), n);
        for ((phase, il, ip), (_, cl, cp)) in interim.iter().zip(&core) {
            let line = serde_json::json!({"n": n, "phase": phase, "current_live": il,
                "current_peak": ip, "core_live": cl, "core_peak": cp});
            println!("PHASE {line}");
        }
        held.push((n, core[3].1));
    }
    let (small, large) = (held[0].1, held[1].1);
    let a_note = (large - small) / (10_000 - 10);
    println!("CORE a note after typing: {a_note} bytes");
    assert!(a_note <= CORE_BYTES_A_NOTE, "{a_note} bytes a note");
}
