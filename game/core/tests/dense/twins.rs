//! Twin games: one written with the ordinary traversal, one with the dense form
//! (LLP 1183.005 P1), which must keep the same world. The wasm digest
//! (`examples/dense_digest.rs`) builds this file too.
#![allow(dead_code)]

use exact_game_core::math::{Pose, Quat, Vec3};
use exact_game_core::*;

/// Where the rows are: `n` entities; with `holes`, one in seven has no `Step`
/// and one in eleven is despawned; with `empty`, the entities of the second page
/// have none of the components the tick reads. A tick at `panic_at` (other than
/// zero) panics inside its first loop, after writing a row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
pub struct Layout {
    pub n: u32,
    pub holes: bool,
    pub empty: bool,
    pub panic_at: u32,
}

impl Layout {
    pub const fn of(n: u32, holes: bool, empty: bool) -> Layout {
        Layout {
            n,
            holes,
            empty,
            panic_at: 0,
        }
    }
}

/// One row, a partial page of 513, and pages with holes, an empty page and a
/// partial last page.
#[cfg(not(miri))]
pub const LAYOUTS: [Layout; 3] = [
    Layout::of(1, false, false),
    Layout::of(513, false, false),
    Layout::of(1600, true, true),
];

/// Under Miri, one row and a whole page with one row past it.
#[cfg(miri)]
pub const LAYOUTS: [Layout; 2] = [Layout::of(1, false, false), Layout::of(513, false, false)];

/// The last of the layouts: the one with the most pages.
pub const LAST: Layout = LAYOUTS[LAYOUTS.len() - 1];

/// Written by the first loop.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Data)]
pub struct Count(pub u32);
/// The first loop's second written term.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Data)]
pub struct Heat(pub u32);
/// Read beside `Count`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Data)]
pub struct Step(pub u32);
/// Each tick's turn of an entity's transform.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Spin(pub Quat);
/// What `present` shows of a `Count`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown(pub u32);

components! {
    saved: [Count, Heat, Step, Spin],
    looks: [Shown],
}

pub struct Twins<const DENSE: bool>;

fn count(step: &Step, count: &mut Count, heat: &mut Heat) {
    count.0 = count.0.wrapping_mul(31).wrapping_add(step.0);
    heat.0 = heat.0.wrapping_add(count.0 >> 7);
}

fn turn(spin: &Spin, t: &mut Transform) {
    t.0.rotation = (spin.0 * t.0.rotation).normalize();
    t.0.translation.y += 0.25;
}

impl<const DENSE: bool> Game for Twins<DENSE> {
    type Args = Layout;
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(w: &mut World, l: &Layout) {
        for i in 0..l.n {
            let e = w.spawn(Heat(i));
            if l.empty && (512..1024).contains(&i) {
                continue;
            }
            let axis = Vec3::new(1.0, (i % 5) as f32, (i % 3) as f32 + 0.5).normalize_or_zero();
            let mut pose = Pose::IDENTITY;
            pose.translation = Vec3::new(i as f32, 1.0, 2.0);
            pose.rotation = Quat::from_axis_angle(axis, 0.3 + (i % 9) as f32 * 0.1);
            w.insert(e, Count(i));
            w.insert(e, Transform(pose));
            w.insert(
                e,
                Spin(Quat::from_axis_angle(axis, 0.01 * (1 + i % 4) as f32)),
            );
            if !(l.holes && i % 7 == 3) {
                w.insert(e, Step(i.wrapping_mul(2_654_435_761)));
            }
            if l.holes && i % 11 == 5 {
                w.despawn(e);
            }
        }
    }
    fn tick(w: &mut World, _: &Input, l: &Layout) {
        let panics = l.panic_at != 0 && w.tick().0 == l.panic_at as u64;
        match DENSE {
            true => w.query::<(&Step, &mut Count, &mut Heat)>().for_each_run(
                |_, (step, counts, heat)| {
                    for ((step, c), h) in step.iter().zip(counts).zip(heat) {
                        count(step, c, h);
                        assert!(!panics, "inside");
                    }
                },
            ),
            false => {
                w.query::<(&Step, &mut Count, &mut Heat)>()
                    .for_each(|(step, mut c, mut h)| {
                        count(step, &mut c, &mut h);
                        assert!(!panics, "inside");
                    })
            }
        }
        match DENSE {
            true => w
                .query::<(&Spin, &mut Transform)>()
                .for_each_run(|_, (spin, t)| spin.iter().zip(t).for_each(|(s, t)| turn(s, t))),
            false => w
                .query::<(&Spin, &mut Transform)>()
                .for_each(|(s, mut t)| turn(s, &mut t)),
        }
        // Every 37 ticks the layout changes: one entity goes, one comes.
        if w.tick().0 % 37 == 36 && l.n > 1 {
            let all: Vec<Entity> = w.query::<&Heat>().iter().map(|(e, _)| e).collect();
            w.despawn(all[(w.tick().0 * 13) as usize % all.len()]);
            w.spawn((Count(7), Heat(0), Step(3)));
        }
    }
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Count>(w, |_, c, out| {
            out.look(Shown(c.0));
        });
    }
}

/// The world's hash after each of `ticks` ticks of a layout.
pub fn hashes<const DENSE: bool>(layout: Layout, ticks: u64) -> Vec<u64> {
    let mut sim = Sim::new::<Twins<DENSE>>(layout, 5, Identity::default()).unwrap();
    (0..ticks)
        .map(|_| {
            sim.step(1);
            sim.hash()
        })
        .collect()
}

/// One digest of every tick's hash, over every layout: what the wasm build
/// exports and the native check pins.
pub fn digest<const DENSE: bool>(ticks: u64) -> u64 {
    let mut digest = 0xcbf2_9ce4_8422_2325u64;
    for layout in LAYOUTS {
        for hash in hashes::<DENSE>(layout, ticks) {
            digest = (digest ^ hash).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    digest
}
