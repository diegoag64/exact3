//! A value nested in records a save evolved is read once however deep: planning a
//! record steps over its fields by their tables and decodes none of them. Counted
//! through real derives at depths 3 and 24, each level adding a defaulted field
//! around its child over one saved byte. The bound, stated before the run: the byte
//! is read at most `2 * depth` times and the decode allocates at most `2 * depth`
//! times (field offsets and default bytes a level). Decoding to step over a field
//! reads it `2^depth` times.

use exact_game_core::data::{CodecFault, DecodeError, Reader, SavedField, Shape, Wire, Writer};
use exact_game_core::Data;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    static READS: Cell<usize> = const { Cell::new(0) };
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}

/// Counts this thread's allocations, so the other tests' threads do not.
struct Counting;

// SAFETY: every call is forwarded unchanged to the system allocator; the count is a
// thread-local `Cell` with no destructor, which allocates nothing to update.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = ALLOCATIONS.try_with(|n| n.set(n.get() + 1));
        // SAFETY: the caller's layout is passed through as `GlobalAlloc::alloc` requires.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` came from `System.alloc` with this layout.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

/// Reads past this many are refused, so a decode that multiplies its reads stops.
const LIMIT: usize = 1_000;

/// One saved byte whose every read is counted.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Byte(u8);

impl Data for Byte {
    fn encode(&self, w: &mut Writer) {
        w.u8(self.0);
    }
    fn decode(r: &mut Reader) -> Result<Self, DecodeError> {
        let reads = READS.with(|n| n.replace(n.get() + 1) + 1);
        if reads > LIMIT {
            let what = "a byte read at most a thousand times";
            return Err(DecodeError::Invalid {
                at: r.position(),
                what,
            });
        }
        r.u8().map(Byte)
    }
    fn shape() -> Shape {
        Shape::U8
    }
}

impl SavedField for Byte {
    const INLINE: bool = true;
}

/// Pairs of records under one name: the saved one holds its child, the current one
/// its child and a defaulted field.
macro_rules! nest {
    ($old:ty, $new:ty;) => {};
    ($old:ty, $new:ty; $o:ident $n:ident $name:tt $(, $($rest:tt)*)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Data)]
        #[data(name = $name)]
        struct $o {
            child: $old,
        }
        #[derive(Clone, Copy, Debug, PartialEq, Data)]
        #[data(name = $name)]
        struct $n {
            child: $new,
            #[data(default)]
            added: bool,
        }
        nest!($o, $n; $($($rest)*)?);
    };
}

nest!(Byte, Byte;
    O1 N1 "n1", O2 N2 "n2", O3 N3 "n3", O4 N4 "n4", O5 N5 "n5", O6 N6 "n6",
    O7 N7 "n7", O8 N8 "n8", O9 N9 "n9", O10 N10 "n10", O11 N11 "n11", O12 N12 "n12",
    O13 N13 "n13", O14 N14 "n14", O15 N15 "n15", O16 N16 "n16", O17 N17 "n17",
    O18 N18 "n18", O19 N19 "n19", O20 N20 "n20", O21 N21 "n21", O22 N22 "n22",
    O23 N23 "n23", O24 N24 "n24",
);

struct Read<N> {
    value: Result<N, DecodeError>,
    reads: usize,
    allocations: usize,
    sentinel: Result<u32, DecodeError>,
}

/// Decodes `old`, saved under its own declaration, as `N`, counting the byte's reads
/// and the decode's allocations, then reads the word saved after it.
fn read<O: Data, N: Data>(old: O, fault: CodecFault) -> Read<N> {
    let mut wire = Wire::default();
    O::shape().evolved(&N::shape(), 0, &mut wire).unwrap();
    let mut w = Writer::new();
    old.encode(&mut w);
    w.u32(0xfeed);
    let bytes = w.into_bytes();
    let mut r = Reader::evolving(&bytes, &wire);
    r.set_fault(fault);
    READS.with(|n| n.set(0));
    let before = ALLOCATIONS.with(Cell::get);
    let value = N::decode(&mut r);
    let allocations = ALLOCATIONS.with(Cell::get) - before;
    let reads = READS.with(Cell::get);
    let sentinel = r.u32();
    Read {
        value,
        reads,
        allocations,
        sentinel,
    }
}

/// The acceptance check at one depth: every failure it finds.
fn accept<O: Data, N: Data + std::fmt::Debug>(
    old: O,
    depth: usize,
    fault: CodecFault,
) -> Vec<String> {
    let read = read::<O, N>(old, fault);
    let mut failures = Vec::new();
    if read.value.is_err() {
        failures.push(format!("depth {depth}: refused {:?}", read.value));
    }
    if read.reads > 2 * depth {
        failures.push(format!(
            "depth {depth}: the byte was read {} times",
            read.reads
        ));
    }
    if read.allocations > 2 * depth {
        failures.push(format!("depth {depth}: {} allocations", read.allocations));
    }
    if read.sentinel != Ok(0xfeed) {
        failures.push(format!(
            "depth {depth}: the next value read {:?}",
            read.sentinel
        ));
    }
    failures
}

fn old3() -> O3 {
    O3 {
        child: O2 {
            child: O1 { child: Byte(7) },
        },
    }
}

macro_rules! wrap {
    ($v:expr; $($o:ident)*) => {{ let v = $v; $(let v = $o { child: v };)* v }};
}

fn old24() -> O24 {
    wrap!(old3(); O4 O5 O6 O7 O8 O9 O10 O11 O12 O13 O14 O15 O16 O17 O18 O19 O20 O21 O22 O23 O24)
}

fn both(fault: CodecFault) -> Vec<String> {
    let mut failures = accept::<O3, N3>(old3(), 3, fault);
    failures.extend(accept::<O24, N24>(old24(), 24, fault));
    failures
}

#[test]
fn a_nested_evolved_value_is_read_once_a_level_and_planned_with_one_allocation_a_level() {
    assert_eq!(both(CodecFault::None), Vec::<String>::new());
    let shallow = read::<O3, N3>(old3(), CodecFault::None);
    println!(
        "depth 3: {} reads, {} allocations",
        shallow.reads, shallow.allocations
    );
    let byte = shallow.value.unwrap().child.child.child;
    assert_eq!(byte, Byte(7), "the innermost value decodes right");
    let deep = read::<O24, N24>(old24(), CodecFault::None);
    println!(
        "depth 24: {} reads, {} allocations",
        deep.reads, deep.allocations
    );
}

#[test]
#[cfg(debug_assertions)]
fn seeded_a_planner_that_decodes_to_skip_is_refused() {
    let failures = both(CodecFault::DecodeToSkip);
    assert!(
        failures
            .iter()
            .any(|f| f.starts_with("depth 3: the byte was read 8 times")),
        "{failures:?}"
    );
    assert!(
        failures.iter().any(|f| f.starts_with("depth 24: refused")),
        "{failures:?}"
    );
}
