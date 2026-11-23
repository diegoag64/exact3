//! Reading what changed allocates nothing: counted by this test binary's allocator.

use exact_game_data::fnv1a;
use exact_game_store::*;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    /// Allocations made by this thread.
    static ALLOCATIONS: Cell<u64> = const { Cell::new(0) };
}

struct Counting;

// SAFETY: every call is the system allocator's, unchanged; the count beside it is
// a thread-local integer that allocates nothing and has no destructor.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = ALLOCATIONS.try_with(|n| n.set(n.get() + 1));
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout)
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

#[derive(Clone, Copy)]
struct Place(u32);

impl Component for Place {
    const ID: u64 = fnv1a(b"Place");
    const LIST: ListId = ListId(3);
    const INDEX: u32 = 0;
    const CLASS: Class = Class::Derived;
    const LISTED: Listed = Listed::by_the_list_macro();
}
impl Stored for Place {}

/// Reads the rows and the pages changed since a revision, through `read`, and
/// requires that to allocate nothing.
fn reading_what_changed_allocates_nothing(
    read: impl Fn(&Store, Revision) -> (usize, usize),
) -> Result<(), String> {
    let kinds = vec![Kind::derived::<Place>(Place::ID, "Place", 512)];
    let mut s = Store::new(512, vec![(ListId(3), kinds)]);
    let entities: Vec<Entity> = (0..2_000u32).map(|i| s.spawn(Place(i))).collect();
    let since = s.revision();
    for entity in entities.iter().step_by(7) {
        s.require_mut::<Place>(*entity).0 += 1;
    }
    let before = ALLOCATIONS.get();
    let (rows, pages) = read(&s, since);
    let made = ALLOCATIONS.get() - before;
    if (rows, pages) != (286, 4) {
        return Err(format!("{rows} rows in {pages} pages read as changed"));
    }
    match made {
        0 => Ok(()),
        made => Err(format!(
            "reading {rows} changed rows allocated {made} times"
        )),
    }
}

#[test]
fn the_rows_and_the_pages_that_changed_are_read_with_no_allocation() {
    reading_what_changed_allocates_nothing(|s, since| {
        (
            s.changed::<Place>(since).count(),
            s.changed_pages::<Place>(since).count(),
        )
    })
    .unwrap();
}

#[test]
fn seeded_a_reader_that_collects_what_changed_is_refused() {
    let refused = reading_what_changed_allocates_nothing(|s, since| {
        let rows: Vec<Entity> = s.changed::<Place>(since).collect();
        (rows.len(), s.changed_pages::<Place>(since).count())
    });
    let refused = refused.unwrap_err();
    assert!(refused.contains("allocated"), "{refused}");
}

/// Allocations on this test's thread, including those in another test module.
pub fn allocations() -> u64 {
    ALLOCATIONS.get()
}
