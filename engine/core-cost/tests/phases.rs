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
/// 1190 C9.2): a note is two boxes, and the 11,803 bytes read are the session's own
/// and what the solvers' job keeps to answer the next turn without laying the list out
/// again. The bound is that reading and what one more node kind's tables would add to
/// each note's two boxes: a table keyed by box, a fifth of the five such tables' 279
/// bytes, and a record of the driver's size (176 bytes) held apart for each box. The
/// reading was 11,989 while a row's title carried an alignment row in the applied
/// scene. Read then, boxes styled alike share one style, and a box that holds its own
/// copy in the job and in the driver leaves 18,098 bytes a note; a job whose tables
/// hold each box's node, answers and questions in place, each question as wide as an
/// intrinsic answer, 12,540; and a bulk turn whose undo and scratch lists keep the
/// capacity it grew them to 32,334. Each is over this bound less those 186 bytes too.
pub const CORE_BYTES_A_NOTE: usize = 11_803 + 279 / 5 + 2 * 176;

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
