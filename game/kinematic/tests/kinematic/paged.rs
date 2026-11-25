//! The pairs in pages (LLP 1183.008.010 H1), as a law at 1,000 and 8,000
//! resting pairs, past the 4,095 a list of 64 KiB held: a checkpoint copies no
//! page; a tick that ends one pair reads a bounded number of pairs and writes a
//! bounded number of pages and rows, the same at both sizes; a restore builds
//! nothing from the saved pairs, so the update after it reads what the pages
//! the restore replaced hold, at most; and a save loads with every pair.

#[cfg(debug_assertions)]
use super::refused;
use super::{inject, reset_work, text, work, Check, Meter};
use exact_game_collide::{self as collide, Collider, Contact, Phase, Shape};
use exact_game_core::math::{Pose, Vec3};
use exact_game_core::*;
use exact_game_physics_kinematic::{self as kinematic, touching, Limits, Seed, Touching};

/// A budget past the most these checks make.
pub struct Many;
impl Limits for Many {
    const PAIRS: usize = 16_384;
}

/// `n` box sensors on a lattice three apart, each with a ball resting inside.
pub struct Resting;

impl Game for Resting {
    type Args = u32;
    fn registration() -> Registration {
        let r = collide::register::<super::Two>(Registration::new());
        kinematic::register::<Many>(r).capability(None, |key| Box::new(Meter(key)))
    }
    fn setup(w: &mut World, n: &u32) {
        touching::begin(w);
        let side = (*n as f64).sqrt().ceil() as u32;
        for k in 0..*n {
            let at = Transform(Pose {
                translation: Vec3::new((3 * (k % side)) as f32, 0.0, (3 * (k / side)) as f32),
                ..Pose::IDENTITY
            });
            let sensor = Collider::sensor(Shape::Box {
                half: Vec3::splat(0.5),
            });
            w.spawn((at, sensor));
            w.spawn((at, Collider::new(Shape::Sphere { radius: 0.2 })));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &u32) {}
}

/// Rows of a page of the world's columns: a restore marks every row of each
/// page it replaced.
const PAGE: u64 = 512;

/// What one update of the resting pairs may do at most: look at the entity
/// that moved and its partner, read their pairs' entries (a range read is a
/// search and the entries it yields), test two pairs, write one row to each
/// of the two sets, and copy the pages on the path to it in each: a set's
/// pages are its directory's nodes, at most its depth on a path (three at
/// both sizes here, four at 64,000).
const LOOKED: u64 = 2;
const VISITED: u64 = 8;

/// The pages each of the two sets has copied and the rows it has written,
/// the saved pairs first, and each one's depth.
fn written(w: &World) -> [(u64, u64, usize); 2] {
    #[cfg(debug_assertions)]
    {
        let (pages, rows) = w.resource::<Touching>().written();
        let saved = (pages, rows, w.resource::<Touching>().depth());
        [saved, touching::derived_written(w).unwrap_or_default()]
    }
    #[cfg(not(debug_assertions))]
    {
        let _ = w;
        [(0, 0, 0); 2]
    }
}

/// What the two sets copied and wrote between two readings, and their depths.
fn between(a: [(u64, u64, usize); 2], b: [(u64, u64, usize); 2]) -> [(u64, u64, usize); 2] {
    [0, 1].map(|i| (b[i].0 - a[i].0, b[i].1 - a[i].1, b[i].2))
}

fn law(n: u32, seeds: &[Seed]) -> Check {
    let mut sim = Sim::new::<Resting>(n, 1, Identity::default()).map_err(text)?;
    inject(&mut sim, seeds, &[]);
    sim.hold_confirmation();
    let begun = sim.edit(|w| touching::update(w).len());
    ensure!(begun == n as usize, "{begun} pairs began of {n}");
    let before = sim.edit(|w| written(w));
    let checkpoint = sim.checkpoint();
    let after = sim.edit(|w| written(w));
    ensure!(
        after == before,
        "at {n} pairs a checkpoint copied pages of the pairs: {:?}",
        between(before, after)
    );
    let ball = Entity {
        index: n + 1,
        generation: 0,
    };
    let (heard, done, copied) = sim.edit(|w| {
        w.require_mut::<Transform>(ball).0.translation.y += 10.0;
        reset_work(w);
        let before = written(w);
        let heard: Vec<Contact> = touching::update(w).iter().copied().collect();
        let after = written(w);
        (heard, work(w).0, between(before, after))
    });
    let want = [Contact::new(
        Entity {
            index: n,
            generation: 0,
        },
        ball,
        Phase::Ended,
    )];
    ensure!(heard == want, "at {n} pairs one ball left: heard {heard:?}");
    eprintln!("{n} pairs, one ended: {done:?}; pages, rows and depth of each set {copied:?}");
    if cfg!(debug_assertions) {
        ensure!(
            done.looked <= LOOKED
                && done.visited <= VISITED
                && done.pairs <= 2
                && done.written == 1
                && done.published == 1
                && copied
                    .iter()
                    .all(|&(pages, rows, depth)| pages <= depth as u64 && rows == 1),
            "at {n} pairs one ended: the update did {done:?} and the two sets copied and wrote \
             {copied:?} pages, rows and depth, past {LOOKED} looked at, {VISITED} read, 2 \
             pairs, one written, a set's depth in pages or one row"
        );
    }
    sim.restore(&checkpoint).map_err(text)?;
    let (again, done) = sim.edit(|w| {
        reset_work(w);
        let heard = touching::update(w);
        (heard.len(), work(w).0)
    });
    eprintln!("{n} pairs, the update after a restore: {done:?}");
    ensure!(
        again == 0,
        "after the restore an update heard {again} contacts"
    );
    let most = 4 * PAGE;
    if cfg!(debug_assertions) {
        ensure!(
            done.visited <= most && done.written == 0,
            "at {n} pairs the update after a restore did {done:?}, past {most} entries read \
             or a write"
        );
    }
    let mut loaded = Sim::load::<Resting>(&sim.save()).map_err(text)?;
    let (kept, heard) = loaded.edit(|w| {
        let kept = w.resource::<Touching>().len();
        (kept, touching::update(w).len())
    });
    ensure!(
        kept == n as usize && heard == 0,
        "loaded, {kept} pairs of {n} were kept and an update heard {heard}"
    );
    Ok(())
}

#[test]
fn pairs_in_pages_cost_what_changed_at_1_000_and_8_000() {
    for n in [1_000, 8_000] {
        law(n, &[]).unwrap();
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_the_pairs_written_whole_are_refused() {
    refused(law(8_000, &[Seed::PublishesWhole]), "one ended");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_restore_that_rebuilds_from_every_pair_is_refused() {
    refused(law(8_000, &[Seed::RestoreRebuilds]), "after a restore did");
}

/// The first pair one world holds and the other does not: a development build
/// or a native host words each side's next pair as its entities; a page's
/// delivery holds the lesser pair's canonical key and whether each side holds it.
#[test]
#[allow(unexpected_cfgs)]
fn the_pairs_first_difference_names_the_pair_one_side_lacks() {
    let pairs = |moved: bool| {
        let mut sim = Sim::new::<Resting>(3, 1, Identity::default()).unwrap();
        sim.edit(|w| {
            if moved {
                let ball = Entity {
                    index: 3,
                    generation: 0,
                };
                w.require_mut::<Transform>(ball).0.translation.y += 10.0;
            }
            touching::update(w);
            w.resource::<Touching>().clone()
        })
    };
    let (a, b) = (pairs(false), pairs(true));
    let held: Vec<_> = a.pairs().copied().collect();
    assert_eq!((held.len(), b.len()), (3, 2));
    let found = a.paged_difference(&b).expect("the pairs differ");
    assert_eq!(found.field, [0]);
    if cfg!(any(
        exact_delivery_refusals,
        exact_kinematic_delivery_refusals,
        all(target_arch = "wasm32", not(debug_assertions))
    )) {
        let read = |side: &str| {
            let hex = side
                .strip_prefix('@')
                .expect("canonical bytes after an `@`");
            let bytes: Vec<u8> = (0..hex.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
                .collect();
            let mut r = data::Reader::new(&bytes);
            let pair = touching::Pair::decode(&mut r).unwrap();
            let value = Option::<()>::decode(&mut r).unwrap();
            r.finish().unwrap();
            (pair, value)
        };
        assert_eq!(read(&found.a), (held[1], Some(())));
        assert_eq!(read(&found.b), (held[1], None));
    } else {
        let words = |p: touching::Pair| format!("{} {}", p.low, p.high);
        assert_eq!(found.a, words(held[1]));
        assert_eq!(found.b, words(held[2]));
    }
    assert_eq!(a.paged_difference(&a.clone()), None);
}
