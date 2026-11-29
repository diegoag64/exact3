//! The picture's values at growth boundaries against the former float definition.
#![cfg(debug_assertions)]
mod support;
use exact_game_3d::{ModelLook, Solid};
use exact_game_core::math::{sin_cos, sqrt, Pose, Quat, Vec3};
use exact_game_core::*;
use exact_game_plant_life::{balance, garden, gardener, look, picture, *};
use exact_game_render_core::Place;
use support::Garden;

struct Still<const STALE: bool>;
impl<const STALE: bool> Game for Still<STALE> {
    type Args = Args;
    fn registration() -> Registration {
        Drawn::registration()
    }
    fn setup(w: &mut World, args: &Args) {
        Drawn::setup(w, args);
    }
    fn tick(_: &mut World, _: &Input, _: &Args) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        if STALE {
            picture::seed_stale_growth(w, p);
        } else {
            picture::present(w, p);
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Data)]
struct PartOf {
    owner: Entity,
    part: u8,
}
fn stepped(at: u64, since: u64, span: u64) -> f32 {
    ((at.saturating_sub(since) as f32 / span as f32).clamp(0.0, 1.0) * 32.0).floor() / 32.0
}
fn values(s: &Sim, entity: Entity, frame: Pose, pieces: &[look::Piece]) -> bool {
    pieces.iter().enumerate().all(|(part, piece)| {
        let owner = Owner::Instance {
            scope: (0, entity.index),
            key: data::encode(&PartOf {
                owner: entity,
                part: part as u8,
            })
            .into(),
        };
        s.looks().row::<Place>(&owner).map(|(v, _)| v) == Some(&Place(frame.compose(piece.pose())))
            && match piece {
                look::Piece::Model(_, m) => {
                    s.looks().row::<ModelLook>(&owner).map(|(v, _)| v) == Some(m)
                }
                look::Piece::Part(p) => {
                    s.looks().row::<Solid>(&owner).map(|(v, _)| v) == Some(&p.solid())
                }
            }
    })
}
fn boundaries(seed: bool, gesture: gardener::Gesture) -> [bool; 3] {
    let mut matching = [true; 3];
    let args = Args::default();
    let sim = if seed {
        Sim::new::<Still<true>>(args, 7, IDENTITY)
    } else {
        Sim::new::<Still<false>>(args, 7, IDENTITY)
    }
    .unwrap();
    let mut g = Garden::of(sim);
    g.sim.step(10_000);
    let mut ids = None;
    g.sim.edit(|w| {
        let plant = garden::plant(w, 1, [0, 0], 0);
        let fruit = garden::bear(w, Seeded::None, plant, 0, 0);
        ids = Some((plant, fruit, farm::gardener_entity(w)));
    });
    let (plant, fruit, gardener) = ids.unwrap();
    let tick = g.sim.tick().0;
    for watered in [false, true] {
        for boundary in 1u64..=32 {
            for side in [-1i64, 0, 1] {
                // Changing away on an already-presented world must replace its wake.
                for away in [0, 517] {
                    let growth = balance::seconds(u64::from(balance::crop(1).grow_s))
                        * if watered { 3 } else { 4 }
                        / 4;
                    let ripening = balance::seconds(u64::from(balance::crop(1).fruit_s))
                        * if watered { 3 } else { 4 }
                        / 4;
                    let elapsed =
                        |span: u64| ((span * boundary).div_ceil(32) as i64 + side).max(0) as u64;
                    g.sim.edit(|w| {
                        w.resource_mut::<GardenClock>().away = away;
                        let p = &mut *w.require_mut::<Plant>(plant);
                        p.planted = tick + away - elapsed(growth);
                        p.grow = growth;
                        p.stage = (elapsed(growth) * 4 / growth).min(3) as u8;
                        p.watered = watered;
                        let f = &mut *w.require_mut::<Fruit>(fruit);
                        f.set_at = tick + away - elapsed(ripening);
                        f.ripe_at = f.set_at + ripening;
                        f.ripe = false;
                        f.watered = watered;
                        let who = &mut *w.require_mut::<Gardener>(gardener);
                        who.gesture = gesture;
                        who.began = Tick(tick - elapsed(who.gesture.ticks()));
                        w.require_mut::<Transform>(gardener).0.translation =
                            Vec3::new(-40.0, 0.0, 0.0);
                    });
                    g.sim.present(&Settings::default());
                    let r = g.r();
                    let p = r.require::<Plant>(plant);
                    let frame = look::plant_frame(garden::plant_anchor(p.tile), p.tile);
                    let progress =
                        stepped(tick + away, p.planted, p.grow) * 4.0 - f32::from(p.stage);
                    matching[0] &= values(
                        &g.sim,
                        plant,
                        frame,
                        &look::plant(p.kind, p.stage, progress, p.watered),
                    );
                    let f = r.require::<Fruit>(fruit);
                    let fruit_frame = Pose {
                        translation: frame
                            .compose(Pose {
                                translation: look::fruit_offset(f.kind, f.slot),
                                ..Pose::IDENTITY
                            })
                            .translation,
                        ..Pose::IDENTITY
                    };
                    let piece = look::fruit(
                        f.kind,
                        f.ripe,
                        f.muts,
                        sqrt(f.weight / balance::crop(f.kind).weight),
                        stepped(tick + away, f.set_at, f.ripe_at - f.set_at),
                        0.0,
                    );
                    matching[1] &= values(&g.sim, fruit, fruit_frame, &[piece]);
                    let who = r.require::<Gardener>(gardener);
                    let t = stepped(tick, who.began.0, who.gesture.ticks());
                    let reach = sin_cos(t * core::f32::consts::PI).0;
                    let frame = Pose {
                        translation: r.require::<Transform>(gardener).0.translation,
                        rotation: Quat::from_axis_angle(Vec3::Y, who.heading),
                        ..Pose::IDENTITY
                    };
                    matching[2] &= values(
                        &g.sim,
                        gardener,
                        frame,
                        &look::gardener(
                            who.stride,
                            who.pace,
                            reach,
                            match gesture {
                                gardener::Gesture::Plant => look::Held::Seed,
                                gardener::Gesture::Water | gardener::Gesture::Refill => {
                                    look::Held::Can
                                }
                                gardener::Gesture::Feed => look::Held::Pouch,
                                _ => look::Held::Nothing,
                            },
                        ),
                    );
                }
            }
        }
    }
    matching
}
#[test]
fn every_boundary_draws_the_float_definition() {
    for gesture in [
        gardener::Gesture::Plant,
        gardener::Gesture::Water,
        gardener::Gesture::Harvest,
        gardener::Gesture::Feed,
        gardener::Gesture::Refill,
    ] {
        assert_eq!(boundaries(false, gesture), [true; 3], "{gesture:?}");
    }
}
#[test]
fn seeded_stale_step_with_correct_wake_is_refused() {
    for gesture in [gardener::Gesture::Water, gardener::Gesture::Harvest] {
        assert_eq!(boundaries(true, gesture), [false; 3]);
    }
}
