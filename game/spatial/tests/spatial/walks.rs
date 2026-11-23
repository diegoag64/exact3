//! What a walk of a cell may skip without changing an answer: what a `within`
//! request's box excludes, and a cell a `nearest` request's `k`th is nearer
//! than. And where the index keeps each entry, which a rebuild checks.
use super::*;
use spatial::Nearest;

/// Which of the checks' worlds, and how many entities.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Placed {
    pub world: u8,
    pub n: u32,
}

impl Placed {
    fn points(&self) -> Vec<[f32; 3]> {
        match self.world {
            0 => vec![[2f32.powi(30), 0.0, 0.0], [0.5, 0.5, 0.5]],
            1 => crowded(self.n),
            2 => (0..40).map(|i| [0.1 + i as f32 * 0.04, 0.5, 0.5]).collect(),
            _ => self.shapes().into_iter().map(|s| s.0).collect(),
        }
    }

    /// The boxes of the corrupted worlds, as centres and half extents, in
    /// cells of two units: a point alone in its cell; a box in two cells and a
    /// point above it, farther than the box's farthest point; and a box in four cells whose nearest point to (3.8, -0.2)
    /// is in a cell other than its least, which is farther than a point in the
    /// request's own cell and is passed over.
    fn shapes(&self) -> Vec<([f32; 3], [f32; 3])> {
        match self.world {
            3 => vec![([1.0; 3], [0.0; 3])],
            4 => vec![
                ([2.0, 1.0, 1.0], [0.5, 0.2, 0.2]),
                ([2.0, 1.0, 3.5], [0.0; 3]),
            ],
            _ => vec![
                ([2.0, 2.0, 1.0], [1.0, 1.0, 0.6]),
                ([3.8, -1.8, 1.0], [0.0; 3]),
            ],
        }
    }
}

struct Points;
impl Game for Points {
    type Args = Placed;
    fn registration() -> Registration {
        meter::register::<Two>(Registration::new())
    }
    fn setup(w: &mut World, args: &Placed) {
        let shapes = args.shapes();
        for (i, [x, y, z]) in args.points().into_iter().enumerate() {
            let pose = Pose {
                translation: Vec3::new(x, y, z),
                ..Pose::IDENTITY
            };
            let half = match args.world {
                0..=2 => [0.0; 3],
                _ => shapes[i].1,
            };
            let half = Vec3::new(half[0], half[1], half[2]);
            w.spawn((Transform(pose), Extent { half }));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &Placed) {}
}

/// A ball about a centre a little below zero, of radius 2^30, and a point at
/// 2^30: `f64` rounds the point's gap from the centre down to the radius, so
/// the test keeps it, while the sum of centre and radius rounds below it. A
/// request's box that is rounded inward, with no margin, refuses the point.
fn ball_edge(seeds: &[Seed]) -> Check {
    let c = -(2f32.powi(-24) + 2f32.powi(-40));
    let r = 2f32.powi(30);
    let placed = Placed { world: 0, n: 2 };
    let mut sim = Sim::new::<Points>(placed, 1, Identity::default()).map_err(text)?;
    inject(&mut sim, seeds);
    sim.edit(|w| {
        let all = boxes(w);
        let center = Vec3::new(c, 0.0, 0.0);
        let want = brute_within(&all, center, r, &Made::ALL);
        let found = spatial::of(w).within(center, r, Filter::ALL);
        ensure!(want.len() == 2, "the scan finds both points: {want:?}");
        ensure!(
            found == want,
            "within a ball whose box rounds inside the point, found {found:?}, not {want:?}"
        );
        Ok(())
    })
}

#[test]
fn a_ball_box_keeps_what_the_test_keeps() {
    ball_edge(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_ball_box_rounded_inward_is_refused() {
    refused(ball_edge(&[Seed::TightBall]), "whose box rounds inside");
}

/// 64 points within a twentieth of the middle of one cell, 32 at the middle of
/// each of the 26 cells about it, and the rest of `n` far off. The bound,
/// stated before the run: the 8 nearest the middle walk the 64 of its own cell
/// and none of the others, every cell about it being a unit from the middle and
/// the eighth nearest a tenth; at 1,000 and at 64,000.
fn crowded(n: u32) -> Vec<[f32; 3]> {
    let mut points = Vec::new();
    for i in 0..64u32 {
        let d = |b: u32| (i >> b & 3) as f32 * 0.015;
        points.push([1.0 + d(0), 1.0 + d(2), 1.0 + d(4)]);
    }
    for dx in -1..=1 {
        for dy in -1..=1 {
            for dz in -1..=1 {
                if (dx, dy, dz) != (0, 0, 0) {
                    let at = [dx, dy, dz].map(|d| 1.0 + 2.0 * d as f32);
                    points.extend((0..32).map(|_| at));
                }
            }
        }
    }
    let far = n as usize - points.len();
    points.extend((0..far).map(|i| [100.0 + (i % 500) as f32 * 2.0, (i / 500) as f32 * 2.0, 1.0]));
    points
}

fn pruned(n: u32, seeds: &[Seed]) -> Check {
    let placed = Placed { world: 1, n };
    let mut sim = Sim::new::<Points>(placed, 1, Identity::default()).map_err(text)?;
    inject(&mut sim, seeds);
    sim.edit(|w| {
        let all = boxes(w);
        let at = Vec3::splat(1.0);
        spatial::of(w);
        meter::reset_work(w);
        let found = spatial::of(w).nearest(at, None, 8, Filter::ALL);
        let work = meter::work(w);
        let want = brute_nearest(&all, at, None, 8, &Made::ALL);
        ensure!(
            same_near(&found, &want),
            "nearest found {found:?}, not {want:?}"
        );
        eprintln!("the 8 nearest among {n}, about crowded cells: {work:?}");
        ensure!(
            !cfg!(debug_assertions) || work.entries <= 64,
            "the 8 nearest among {n} walked {} entries, past the 64 of their own cell",
            work.entries
        );
        Ok(())
    })
}

#[test]
fn a_nearest_request_skips_cells_farther_than_its_kth() {
    for n in [1_000, 64_000] {
        pruned(n, &[]).unwrap();
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_nearest_request_that_walks_every_cell_is_refused() {
    for n in [1_000, 64_000] {
        refused(
            pruned(n, &[Seed::Unpruned]),
            "past the 64 of their own cell",
        );
    }
}

/// Points in one cell, taken out from the middle so that each taking moves
/// another into its gap, and moved within the cell so that each box is written
/// where the index says it is: the kept index is the one rebuilt.
fn kept(seeds: &[Seed]) -> Check {
    let placed = Placed { world: 2, n: 40 };
    let mut sim = Sim::new::<Points>(placed, 1, Identity::default()).map_err(text)?;
    inject(&mut sim, seeds);
    sim.edit(|w| {
        spatial::of(w);
        let all: Vec<Entity> = w.query::<&Extent>().iter().map(|r| r.0).collect();
        for &e in all.iter().skip(5).step_by(7) {
            w.despawn(e);
        }
        w.propagate();
        proven(w, "after takings from one cell")?;
        for &e in all.iter().skip(1).step_by(7) {
            w.require_mut::<Transform>(e).0.translation.y = 0.75;
        }
        w.propagate();
        proven(w, "after moves within one cell")
    })
}

#[test]
fn the_index_keeps_where_each_entry_is() {
    kept(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_taking_that_forgets_where_it_moved_an_entry_is_refused() {
    refused(kept(&[Seed::Unmoved]), "after takings");
}

/// A query of a corrupted world: whether its answer is the scan's, and whether
/// the kept index is the one rebuilt. A `within` on the first layer at the
/// lone point, which is on every layer; the
/// candidates for the two nearest the centre of a box in two cells, which are
/// it and the point above it; and the nearest of a box and a point, from
/// (3.8, -0.2, 1), which is the box.
fn corrupted(world: u8, seeds: &[Seed]) -> (Check, Check) {
    let placed = Placed { world, n: 0 };
    let mut sim = Sim::new::<Points>(placed, 1, Identity::default()).expect("a sim");
    inject(&mut sim, seeds);
    let mut out = (Ok(()), Ok(()));
    sim.edit(|w| {
        let all = boxes(w);
        let answer = |w: &mut World| -> Check {
            let view = spatial::of(w);
            if world == 3 {
                let found = view.within(Vec3::ONE, 0.0, Filter::layers(1));
                let one = Made {
                    filter: Filter::layers(1),
                    every: false,
                    layers: 1,
                    except: None,
                };
                let want = brute_within(&all, Vec3::ONE, 0.0, &one);
                ensure!(found == want, "within found {found:?}, not {want:?}");
                return Ok(());
            }
            if world == 4 {
                let (point, k, max, filter) = (Vec3::new(2.0, 1.0, 1.0), 2, None, Filter::ALL);
                let found = view.candidates(&Nearest {
                    point,
                    max,
                    k,
                    filter,
                });
                let want = brute_nearest_candidates(&all, point, max, k, &Made::ALL);
                ensure!(found == want, "candidates found {found:?}, not {want:?}");
            }
            let (at, k) = match world {
                4 => (Vec3::new(2.0, 1.0, 1.0), 2),
                _ => (Vec3::new(3.8, -0.2, 1.0), 1),
            };
            let found = view.nearest(at, None, k, Filter::ALL);
            let want = brute_nearest(&all, at, None, k, &Made::ALL);
            ensure!(
                same_near(&found, &want),
                "nearest found {found:?}, not {want:?}"
            );
            Ok(())
        };
        out = (answer(w), proven(w, "in a corrupted world"));
    });
    out
}

#[test]
fn the_proof_reads_what_a_query_reads() {
    for world in 3..=5 {
        let (answer, proof) = corrupted(world, &[]);
        answer.unwrap();
        proof.unwrap();
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_corruptions_that_change_an_answer_are_refused() {
    let seeds = [
        (3, Seed::SlotDropped),
        (4, Seed::SpreadCleared),
        (3, Seed::Unmasked),
    ];
    let found: Vec<_> = seeds.iter().map(|&(w, s)| corrupted(w, &[s])).collect();
    eprintln!("{found:?}");
    for (answer, proof) in found {
        refused(answer, "found");
        refused(proof, "is not the one rebuilt");
    }
}

/// A box in a cell is passed over only where the request walked a
/// neighbouring cell that holds it: in the fifth world, the box's least cell
/// is passed over as past the limit, and the box is found in the next.
#[cfg(debug_assertions)]
#[test]
fn seeded_a_box_passed_over_where_its_neighbour_was_not_walked_is_refused() {
    let (answer, proof) = corrupted(5, &[Seed::SkipUnread]);
    refused(answer, "nearest found");
    proof.unwrap();
}
