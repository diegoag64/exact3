//! Joins: a query over three inline components of 16, 24 and 40 bytes, against a
//! loop written by hand over the same pages and one loop over packed arrays of the
//! same data. The gap between the hand-written loop and the packed arrays is the
//! layout's; the gap between the query and the hand-written loop is the query's.

use crate::scramble;
use exact_game_core::*;

#[derive(Clone, Copy, Data)]
pub struct A {
    pub x: f32,
    pub rest: [f32; 3],
}

#[derive(Clone, Copy, Data)]
pub struct B {
    pub y: f32,
    pub rest: [f32; 5],
}

#[derive(Clone, Copy, Data)]
pub struct C {
    pub z: f32,
    pub rest: [f32; 9],
}

components! { saved: [A, B, C] }

/// Every entity has `A` and `B`; one in `one_in`, at random, has `C`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
pub struct Shape {
    pub entities: u32,
    pub one_in: u32,
}

impl Shape {
    pub fn matches(&self, i: u32) -> bool {
        self.one_in <= 1 || scramble(i).is_multiple_of(self.one_in)
    }
    /// The components entity `i` is given (`C` only when it matches).
    pub fn rows(&self, i: u32) -> (A, B, C) {
        let v = i as f32;
        (
            A {
                x: v,
                rest: [0.5; 3],
            },
            B {
                y: v * 0.5,
                rest: [0.25; 5],
            },
            C {
                z: 1.0,
                rest: [2.0; 9],
            },
        )
    }
}

/// The world a join runs over, in pages of `ROWS` rows.
pub struct Joins<const ROWS: usize>;

impl<const ROWS: usize> Game for Joins<ROWS> {
    type Args = Shape;
    fn registration() -> Registration {
        Registration::new().list(list()).page_rows(ROWS)
    }
    fn setup(w: &mut World, shape: &Shape) {
        for i in 0..shape.entities {
            let (a, b, c) = shape.rows(i);
            let entity = w.spawn((a, b));
            if shape.matches(i) {
                w.insert(entity, c);
            }
        }
    }
    fn tick(_: &mut World, _: &Input, _: &Shape) {}
}

pub fn world(shape: Shape, rows: usize) -> Sim {
    let made = match rows {
        64 => Sim::new::<Joins<64>>(shape, 1, Identity::default()),
        _ => Sim::new::<Joins<512>>(shape, 1, Identity::default()),
    };
    made.expect("the bench's registration holds")
}

/// What one join did, by the engine's counters. Every reading is zero in a build
/// that does not count.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Rows the query considered one by one.
    pub inspected: u64,
    /// Presence words the query read.
    pub words: u64,
    pub written: u64,
    /// Rows of `C` marked by the loop.
    pub marked: u64,
    /// Pages of `C` prepared for writing.
    pub prepared: u64,
}

/// What a join of a shape must cost, from the shape alone: the query considers
/// the rows that match and no other, reads one presence word of each of its three
/// terms for every 64 rows of a page that holds a match, and a loop that writes
/// every match prepares each of those pages once.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Law {
    pub matched: u64,
    pub words: u64,
    pub pages: u64,
}

impl Shape {
    pub fn law(&self, rows: u32) -> Law {
        let matched = (0..self.entities).filter(|i| self.matches(*i));
        let mut pages: Vec<u32> = matched.clone().map(|i| i / rows).collect();
        pages.dedup();
        let pages = pages.len() as u64;
        Law {
            matched: matched.count() as u64,
            words: 3 * pages * (rows as u64 / 64),
            pages,
        }
    }
}

/// Runs the reading join, or the writing one, once and counts it: as an iterator,
/// or as a loop over pages when `each`.
pub fn count(sim: &mut Sim, write_rows: bool, each: bool) -> Counts {
    let since = sim.world().revision();
    sim.reset_counters();
    match (write_rows, each) {
        (false, false) => {
            std::hint::black_box(read(&sim.world()));
        }
        (false, true) => {
            std::hint::black_box(read_each(&sim.world()));
        }
        (true, false) => sim.edit(|w| write(w)),
        (true, true) => sim.edit(|w| write_each(w)),
    }
    let c = sim.counters();
    Counts {
        inspected: c.rows_inspected(),
        words: c.words_inspected(),
        written: c.rows_written(),
        marked: sim.world().changed::<C>(since).count() as u64,
        prepared: c.pages_prepared(),
    }
}

/// The reading join's body: one `f32` field of each component into an accumulator.
#[inline(never)]
pub fn read(w: &Read) -> f32 {
    let mut sum = 0.0;
    for (_, (a, b, c)) in w.query::<(&A, &B, &C)>().iter() {
        sum += a.x + b.y + c.z;
    }
    sum
}

/// The same join as a loop over pages.
#[inline(never)]
pub fn read_each(w: &Read) -> f32 {
    let mut sum = 0.0;
    w.query::<(&A, &B, &C)>()
        .for_each(|(a, b, c)| sum += a.x + b.y + c.z);
    sum
}

/// The same body over the same pages and the same matching indexes, written by
/// hand with no query: it is given the indexes that match, finds each one's page
/// and reads its three rows, testing nothing.
///
/// # Safety
/// Every index in `matches` names an entity that has `A`, `B` and `C`, and the
/// indexes are in order.
#[inline(never)]
pub unsafe fn read_by_hand(w: &Read, matches: &[u32]) -> f32 {
    let (a, b, c) = (w.pages::<A>(), w.pages::<B>(), w.pages::<C>());
    let (rows, mut sum, mut next) = (a.rows(), 0.0, 0);
    for page in 0..c.len() {
        // A page with no `C` holds no match.
        let (Some(a), Some(b), Some(c)) = (a.page(page), b.page(page), c.page(page)) else {
            continue;
        };
        let (a, b, c, end) = (a.rows(), b.rows(), c.rows(), ((page + 1) * rows) as u32);
        while next < matches.len() && matches[next] < end {
            let row = matches[next] as usize & (rows - 1);
            // SAFETY: the caller's contract: this entity has all three components,
            // so its row of each page is initialized.
            sum += unsafe {
                a[row].assume_init_ref().x + b[row].assume_init_ref().y + c[row].assume_init_ref().z
            };
            next += 1;
        }
    }
    sum
}

/// The same body over three packed arrays holding only the matching rows.
#[inline(never)]
pub fn read_packed(a: &[A], b: &[B], c: &[C]) -> f32 {
    let mut sum = 0.0;
    for i in 0..a.len() {
        sum += a[i].x + b[i].y + c[i].z;
    }
    sum
}

/// The writing join's body: every match's `C` is written.
#[inline(never)]
pub fn write(w: &World) {
    for (_, (a, b, mut c)) in w.query::<(&A, &B, &mut C)>().iter() {
        c.z = a.x + b.y;
    }
}

/// The same writes as a loop over pages.
#[inline(never)]
pub fn write_each(w: &World) {
    w.query::<(&A, &B, &mut C)>()
        .for_each(|(a, b, mut c)| c.z = a.x + b.y);
}

#[inline(never)]
pub fn write_packed(a: &[A], b: &[B], c: &mut [C]) {
    for i in 0..a.len() {
        c[i].z = a[i].x + b[i].y;
    }
}

/// One row of the joins table.
pub struct Row {
    pub shape: Shape,
    pub rows: usize,
    pub write: bool,
    pub law: Law,
    pub counts: Counts,
    /// Nanoseconds a matching row: the query as an iterator, the query as a loop
    /// over pages, the loop written by hand (reading joins only) and the packed
    /// arrays.
    pub iter: f64,
    pub each: f64,
    pub hand: f64,
    pub packed: f64,
}

/// Times one join in each of its forms.
#[cfg(not(target_arch = "wasm32"))]
pub fn measure(shape: Shape, rows: usize, write_rows: bool) -> Row {
    use std::hint::black_box;
    let mut sim = world(shape, rows);
    let (law, counts) = (shape.law(rows as u32), count(&mut sim, write_rows, true));
    let matches: Vec<u32> = (0..shape.entities).filter(|i| shape.matches(*i)).collect();
    let (mut a, mut b, mut c) = (Vec::new(), Vec::new(), Vec::new());
    for (x, y, z) in matches.iter().map(|i| shape.rows(*i)) {
        a.push(x);
        b.push(y);
        c.push(z);
    }
    let per_row = |nanos: f64| nanos / law.matched.max(1) as f64;
    let (iter, each, hand, packed) = if write_rows {
        (
            crate::least(400, || sim.edit(|w| write(black_box(w)))),
            crate::least(400, || sim.edit(|w| write_each(black_box(w)))),
            f64::NAN,
            crate::least(400, || write_packed(&a, &b, black_box(&mut c))),
        )
    } else {
        let w = sim.world();
        let time = |run: &dyn Fn() -> f32| {
            crate::least(400, || {
                black_box(run());
            })
        };
        (
            time(&|| read(black_box(&w))),
            time(&|| read_each(black_box(&w))),
            // SAFETY: `matches` holds, in order, the indexes `setup` gave all three
            // components.
            time(&|| unsafe { read_by_hand(black_box(&w), black_box(&matches)) }),
            time(&|| read_packed(&a, &b, black_box(&c))),
        )
    };
    Row {
        shape,
        rows,
        write: write_rows,
        law,
        counts,
        iter: per_row(iter),
        each: per_row(each),
        hand: per_row(hand),
        packed: per_row(packed),
    }
}
