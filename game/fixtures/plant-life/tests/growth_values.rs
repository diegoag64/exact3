//! GPU GrowTrack values and gardener gesture boundary checks.
#![cfg(debug_assertions)]
mod support;
use exact_game_3d::{GrowTrack, ModelLook, Solid};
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

fn gardener_values(s: &Sim, entity: Entity, frame: Pose, pieces: &[look::Piece]) -> bool {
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

fn entity_piece_matches(s: &Sim, owner: &Owner, frame: Pose, piece: &look::Piece) -> bool {
    s.looks().row::<Place>(owner).map(|(v, _)| v) == Some(&Place(frame.compose(piece.pose())))
        && match piece {
            look::Piece::Model(_, m) => {
                s.looks().row::<ModelLook>(owner).map(|(v, _)| v) == Some(m)
            }
            look::Piece::Part(p) => {
                s.looks().row::<Solid>(owner).map(|(v, _)| v) == Some(&p.solid())
            }
        }
}

fn crop_gpu_values(g: &Garden, plant: Entity, fruit: Entity) -> [bool; 2] {
    let r = g.r();
    let away = r.resource::<GardenClock>().away;
    let p = r.require::<Plant>(plant);
    let frame = look::plant_frame(garden::plant_anchor(p.tile), p.tile);
    let track = if p.stage < garden::MATURE {
        let s0 = p.planted + (p.grow * u64::from(p.stage)) / u64::from(garden::MATURE);
        let s1 = p.planted + (p.grow * u64::from(p.stage + 1)) / u64::from(garden::MATURE);
        let dur = s1.saturating_sub(s0).max(1).min(u64::from(u32::MAX)) as u32;
        Some(GrowTrack::new(
            s0.saturating_sub(away),
            dur,
            1.0,
            look::stage_scale(p.stage, 1.0),
        ))
    } else {
        None
    };
    let [soil, crop] = look::plant_gpu(p.kind, p.stage, p.watered, track);
    let mound_owner = Owner::Instance {
        scope: (0, plant.index),
        key: data::encode(&0u8).into(),
    };
    let plant_ok = entity_piece_matches(&g.sim, &Owner::Entity(plant), frame, &crop)
        && entity_piece_matches(&g.sim, &mound_owner, frame, &soil);

    let f = r.require::<Fruit>(fruit);
    let size = sqrt(f.weight / balance::crop(f.kind).weight);
    let f_track = if !f.ripe {
        let dur = f
            .ripe_at
            .saturating_sub(f.set_at)
            .max(1)
            .min(u64::from(u32::MAX)) as u32;
        Some(GrowTrack::new(
            f.set_at.saturating_sub(away),
            dur,
            0.35,
            0.90,
        ))
    } else {
        None
    };
    let f_piece = look::fruit_gpu(f.kind, f.ripe, f.muts, size, f_track, 0.0);
    let at = Pose {
        translation: frame
            .compose(Pose {
                translation: look::fruit_offset(f.kind, f.slot),
                ..Pose::IDENTITY
            })
            .translation,
        ..Pose::IDENTITY
    };
    let fruit_ok = entity_piece_matches(&g.sim, &Owner::Entity(fruit), at, &f_piece);
    [plant_ok, fruit_ok]
}

fn first_tick(span: u64, step: u64) -> u64 {
    let (mut low, mut high) = (0, span);
    while low < high {
        let at = low + (high - low) / 2;
        if stepped(at, 0, span) < step as f32 / 32.0 {
            low = at + 1;
        } else {
            high = at;
        }
    }
    low
}

#[test]
fn every_gesture_boundary_draws_the_float_definition() {
    for gesture in [
        gardener::Gesture::Plant,
        gardener::Gesture::Water,
        gardener::Gesture::Harvest,
        gardener::Gesture::Feed,
        gardener::Gesture::Refill,
    ] {
        let mut g = Garden::of(Sim::new::<Still<false>>(Args::default(), 7, IDENTITY).unwrap());
        let gardener = g.r().query::<&Gardener>().iter().next().unwrap().0;
        let span = gesture.ticks();
        g.sim.edit(|w| {
            let mut who = w.require_mut::<Gardener>(gardener);
            who.gesture = gesture;
            who.began = Tick(0);
        });
        for step in 1..=32 {
            let edge = first_tick(span, step);
            for at in [edge.saturating_sub(1), edge] {
                if at < g.sim.tick().0 {
                    continue;
                }
                while g.sim.tick().0 < at {
                    g.sim.step(1);
                }
                g.sim.present(&Settings::default());
                let r = g.r();
                let who = r.require::<Gardener>(gardener);
                let t = stepped(at, 0, span);
                let (reach, _) = sin_cos(t * core::f32::consts::PI);
                let frame = Pose {
                    translation: r.require::<Transform>(gardener).0.translation,
                    rotation: Quat::from_axis_angle(Vec3::Y, who.heading),
                    ..Pose::IDENTITY
                };
                let held = match gesture {
                    gardener::Gesture::Plant => look::Held::Seed,
                    gardener::Gesture::Water | gardener::Gesture::Refill => look::Held::Can,
                    gardener::Gesture::Feed => look::Held::Pouch,
                    gardener::Gesture::Harvest => look::Held::HarvestArc(t),
                    gardener::Gesture::None => look::Held::Nothing,
                };
                assert!(
                    gardener_values(
                        &g.sim,
                        gardener,
                        frame,
                        &look::gardener(who.stride, who.pace, reach, held),
                    ),
                    "{gesture:?} at tick {at}"
                );
            }
        }
    }
}

#[test]
fn seeded_stale_step_with_correct_wake_is_refused() {
    let mut g = Garden::of(Sim::new::<Still<true>>(Args::default(), 7, IDENTITY).unwrap());
    let gardener = g.r().query::<&Gardener>().iter().next().unwrap().0;
    g.sim.edit(|w| {
        let mut who = w.require_mut::<Gardener>(gardener);
        who.gesture = gardener::Gesture::Water;
        who.began = Tick(0);
    });
    g.sim.step(3);
    g.sim.present(&Settings::default());
    let r = g.r();
    let who = r.require::<Gardener>(gardener);
    let t = stepped(3, 0, gardener::Gesture::Water.ticks());
    let (reach, _) = sin_cos(t * core::f32::consts::PI);
    let frame = Pose {
        translation: r.require::<Transform>(gardener).0.translation,
        rotation: Quat::from_axis_angle(Vec3::Y, who.heading),
        ..Pose::IDENTITY
    };
    assert!(!gardener_values(
        &g.sim,
        gardener,
        frame,
        &look::gardener(who.stride, who.pace, reach, look::Held::Can),
    ));
}

#[test]
fn gpu_grow_track_encodes_exact_span_and_updates_on_water_and_away() {
    let mut g = Garden::of(Sim::new::<Still<false>>(Args::default(), 7, IDENTITY).unwrap());
    let (plant, fruit) = g.sim.edit(|w| {
        let plant = garden::plant(w, 1, [0, 0], 0);
        let fruit = garden::bear(w, Seeded::None, plant, 0, 0);
        {
            let mut p = w.require_mut::<Plant>(plant);
            p.planted = 0;
            p.grow = 1024;
            p.stage = 0;
        }
        let mut f = w.require_mut::<Fruit>(fruit);
        f.set_at = 0;
        f.ripe_at = 1024;
        (plant, fruit)
    });
    g.sim.present(&Settings::default());
    assert_eq!(crop_gpu_values(&g, plant, fruit), [true, true]);

    // Mid-stage ticks wake zero crop scopes (GPU evaluates smooth scale directly).
    g.sim.step(12);
    let report = g.sim.present(&Settings::default());
    assert_eq!(report.scopes_rerun, 1, "only sky reads every tick");
    assert_eq!(crop_gpu_values(&g, plant, fruit), [true, true]);

    // Watering shifts remaining grow span and immediately updates GrowTrack.
    g.sim.edit(|w| {
        garden::water(w, plant, w.tick().0);
    });
    g.sim.present(&Settings::default());
    assert_eq!(crop_gpu_values(&g, plant, fruit), [true, true]);

    // Away time shifts the GrowTrack start tick cleanly.
    g.sim.edit(|w| {
        farm::away(w, Seeded::None, 7).unwrap();
    });
    g.sim.present(&Settings::default());
    assert_eq!(crop_gpu_values(&g, plant, fruit), [true, true]);
}
