//! Law 6 compares ordered renderer reports with the particle definition.
mod common;
use common::*;
use exact_game_2d::{Blend, Order, Sprite, Sprites};
use exact_game_core::{
    math::{Pose, Vec2},
    *,
};
use exact_game_fx::{
    effects, Content, Effect, Emit, Generation, Particle, Particles, Ring, Table, Time,
};
use exact_game_render_core::{Placed, Renderer};
type ParticlePlace = (f32, [u8; 4], (Tick, u8));
type Snapshot = Vec<(Owner, Placed, Option<ParticlePlace>)>;

effects! {
    hz: 60;
    pub BURST = Effect::burst(24).life(36).speed(1.0, 4.0).size(0.4, 0.1).colour([255, 90, 30, 255], [20, 30, 60, 0]);
    pub STREAM = Effect::rate(200.0).life(36).speed(1.0, 4.0).size(0.4, 0.1).colour([255, 90, 30, 255], [20, 30, 60, 0]);
}
#[derive(Clone, Copy, Data)]
struct Cause {
    mode: u32,
    since: u64,
    density: f32,
    altered: bool,
}
components! { saved: [Cause], }
struct Scene;
fn density(tick: u64) -> f32 {
    1.0 - tick.min(60) as f32 / 80.0
}
fn look(c: &Cause) -> Emit {
    match c.mode {
        0 => Emit::burst(BURST).at(Tick(c.since)),
        2 => Emit::stream(STREAM)
            .since(Tick(45))
            .earlier(Emit::stream(STREAM).since(Tick(40)).until(Tick(45))),
        3 => Emit::stream(STREAM).order_y(),
        4 => Emit::stream(STREAM).density(c.density),
        5 => {
            let first = Emit::stream(STREAM).since(Tick(40));
            let second = Emit::stream(STREAM)
                .since(Tick(45))
                .earlier(first.clone().until(Tick(45)));
            match c.since {
                40 => first,
                45 => second,
                _ => Emit::stream(STREAM).since(Tick(52)).earlier(if c.altered {
                    first.until(Tick(45))
                } else {
                    second.until(Tick(52))
                }),
            }
        }
        _ => Emit::stream(STREAM).density(0.625),
    }
    .seed(37)
}
impl Game for Scene {
    type Args = u32;
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_fx::list())
            .list(exact_game_2d::list())
    }
    fn setup(w: &mut World, &mode: &Self::Args) {
        w.spawn((
            Cause {
                mode,
                since: 40,
                density: 1.0,
                altered: false,
            },
            Transform(at(0.0, 1.0, 0.0)),
        ));
        w.spawn(Transform(Pose::IDENTITY));
    }
    fn tick(w: &mut World, _: &Input, _: &Self::Args) {
        let tick = w.tick().0 + 1;
        w.query::<(&mut Cause, &mut Transform)>()
            .for_each(|(mut c, mut pose)| {
                if c.mode == 4 {
                    c.density = if c.altered { 0.875 } else { density(tick) };
                }
                if c.mode == 5 && (tick == 45 || tick == 52) {
                    c.since = tick;
                }
                if c.mode == 3 && tick == 45 {
                    pose.0.translation.y = -1.0;
                }
            });
    }
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Transform>(w, |entity, _, out| {
            if let Some(c) = w.get::<Cause>(entity) {
                let emit = look(&c);
                out.look(if c.altered && c.mode < 4 {
                    emit.seed(w.tick().0 as u32)
                } else {
                    emit
                });
            } else {
                out.look(
                    Sprite::cell(0, Vec2::ONE)
                        .blend(Blend::Alpha)
                        .order(Order::Y),
                );
            }
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(8.0)));
    }
}
fn attach(sim: &mut Sim) -> (Renderer, View) {
    let mut r = new_renderer(
        Sprites::without_atlas().particles_reported_with(EFFECTS, Default::default()),
        1,
    );
    let mut v = view(128, 128, 1.0);
    r.advance(sim, &mut [&mut v], 0, &Settings::default());
    (r, v)
}
fn snapshot(r: &Renderer, s: &Sim, v: &View) -> Snapshot {
    let report = r.report(s, v, 1.0);
    report
        .seen
        .into_iter()
        .enumerate()
        .map(|(at, row)| {
            let detail = report
                .particles
                .iter()
                .flatten()
                .find_map(|&(index, p)| (index == at).then_some(p));
            (row.owner, row.placed, detail)
        })
        .collect()
}

fn expected(s: &Sim, ring: Option<&Ring>) -> Vec<Particle> {
    let (table, _) = EFFECTS.compile(60, 1).unwrap().into_parts();
    let entity = Entity {
        index: 0,
        generation: 0,
    };
    let c = s.world().require::<Cause>(entity);
    let owner = Owner::Entity(entity);
    let pose = s.world().require::<Transform>(entity).0;
    let emit = look(&c);
    let mut rows = Vec::new();
    for generation in std::iter::once(&emit.now).chain(emit.earlier.iter()) {
        rows.extend(derive(&table, generation, &owner, pose, ring, s.tick()));
    }
    rows
}
fn derive(
    table: &Table,
    look: &Generation,
    owner: &Owner,
    pose: Pose,
    ring: Option<&Ring>,
    tick: Tick,
) -> Vec<Particle> {
    let particles = Particles {
        effect: table.effect(look.effect).unwrap(),
        look,
        owner,
        pose,
        ring,
        dimensions: 2,
    };
    (0..particles.effect.slots)
        .filter_map(|slot| particles.at(slot, Time { tick, phase: 0 }).unwrap())
        .collect()
}
fn definition(report: &[(Owner, Placed, Option<ParticlePlace>)], expected: &[Particle]) -> Check {
    let actual: Vec<_> = report
        .iter()
        .filter_map(|(_, p, detail)| detail.map(|detail| (p, detail)))
        .collect();
    ensure!(
        actual.len() == expected.len(),
        "particle definition count: {} != {}",
        actual.len(),
        expected.len()
    );
    for ((placed, detail), particle) in actual.into_iter().zip(expected) {
        ensure!(
            detail.2 == (particle.birth, particle.phase)
                && detail.1 == particle.colour
                && detail.0 == particle.size,
            "particle definition fields"
        );
        let half = particle.size * 8.0;
        let x = 64.0 + particle.position.x * 16.0;
        let y = 64.0 - particle.position.y * 16.0;
        let rect = [x - half, y - half, x + half, y + half];
        ensure!(
            placed
                .rect
                .into_iter()
                .zip(rect)
                .all(|(a, b)| (a - b).abs() < 0.0001),
            "particle definition rectangle: {:?} != {rect:?}",
            placed.rect
        );
        ensure!(
            (placed.depth - 0.5).abs() < 0.0001
                && placed.layer == 0
                && placed.tint == particle.colour,
            "particle definition placement"
        );
    }
    Ok(())
}
fn replay(mode: u32, seed: u8) -> Check {
    let mut sim = Sim::new::<Scene>(mode, 1, Identity::default()).unwrap();
    sim.hold_confirmation();
    if seed == 6 {
        sim.edit(|w| w.query::<&mut Cause>().for_each(|mut c| c.altered = true));
    }
    let (mut r, mut v) = attach(&mut sim);
    let mut before_cross = None;
    for tick in 1..=50 {
        r.advance(&mut sim, &mut [&mut v], 1, &Settings::default());
        if tick == 44 {
            before_cross = Some(snapshot(&r, &sim, &v));
        }
    }
    r.frame(&sim, &v, 1.0, target(0, 1));
    let continuous = snapshot(&r, &sim, &v);
    definition(&continuous, &expected(&sim, None))?;
    if mode == 3 {
        let before = before_cross.unwrap();
        let mut after = continuous.clone();
        if seed == 3 {
            after = before.clone();
        }
        ensure!(
            before.first().unwrap().2.is_some() && after.last().unwrap().2.is_some(),
            "owner crossing changes report order"
        );
    }
    let cp = sim.checkpoint();
    let save = sim.save();
    let mut fork = sim
        .fork(ForkBudget {
            ticks: 10,
            bytes: u64::MAX,
        })
        .unwrap();
    r.advance(&mut sim, &mut [&mut v], 10, &Settings::default());
    r.frame(&sim, &v, 1.0, target(0, 1));
    #[cfg(debug_assertions)]
    let before = r.counters();
    sim.restore(&cp).unwrap();
    if seed == 5 {
        r.sync(&sim, &[&v]);
    }
    r.advance(&mut sim, &mut [&mut v], 0, &Settings::default());
    let mut restored = snapshot(&r, &sim, &v);
    if seed == 1 {
        restored.pop();
    }
    ensure!(restored == continuous, "restored ordered report differs");
    r.frame(&sim, &v, 1.0, target(0, 1));
    #[cfg(debug_assertions)]
    {
        let after = r.counters();
        // The ordinary sprite writes one record and one payload; particles add none.
        ensure!(
            after.records_written - before.records_written == 1
                && after.payloads_written - before.payloads_written == 1
                && after.order_entries_written == before.order_entries_written
                && after.poses_written == before.poses_written
                && after.bytes_uploaded - before.bytes_uploaded == 68,
            "restore writes particle bytes"
        );
    }
    let mut loaded = Sim::load::<Scene>(&save).unwrap();
    for (at, s) in [&mut loaded, &mut fork].into_iter().enumerate() {
        let (r, v) = attach(s);
        let mut rows = snapshot(&r, s, &v);
        if seed == 2 && at == 0 {
            rows.pop();
        }
        if seed == 4 && at == 1 {
            rows.pop();
        }
        ensure!(rows == continuous, "load or fork ordered report differs");
    }
    Ok(())
}
#[test]
fn law6_burst_stream_generations_and_crossing_restore_load_and_fork() {
    for mode in 0..4 {
        replay(mode, 0).unwrap();
    }
}
#[cfg(debug_assertions)]
#[test]
fn seeded_restore_load_fork_and_stale_order_are_refused() {
    for mode in 0..4 {
        refused(replay(mode, 5), "restore writes particle bytes");
        refused(replay(mode, 6), "particle definition");
        for seed in [1, 2, 4] {
            refused(replay(mode, seed), "ordered report differs");
        }
    }
    refused(replay(3, 3), "crossing changes report order");
}
fn history(seed: u8) -> Check {
    let mut sim = Sim::new::<Scene>(4, 1, Identity::default()).unwrap();
    sim.hold_confirmation();
    let (mut r, mut v) = attach(&mut sim);
    let mut ring = Ring::new(36);
    ring.sample_density(Tick(0), 65536);
    for tick in 1..=50 {
        r.advance(&mut sim, &mut [&mut v], 1, &Settings::default());
        ring.sample_density(Tick(tick), (density(tick) * 65536.0 + 0.5) as u32);
    }
    let continuous = snapshot(&r, &sim, &v);
    definition(
        &continuous,
        &expected(&sim, if seed == 1 { None } else { Some(&ring) }),
    )?;
    let cp = sim.checkpoint();
    let save = sim.save();
    let mut fork = sim
        .fork(ForkBudget {
            ticks: 10,
            bytes: u64::MAX,
        })
        .unwrap();
    for _ in 0..10 {
        r.advance(&mut sim, &mut [&mut v], 1, &Settings::default());
    }
    sim.restore(&cp).unwrap();
    r.advance(&mut sim, &mut [&mut v], 0, &Settings::default());
    ensure!(
        snapshot(&r, &sim, &v) == continuous,
        "restored density history differs"
    );
    let mut loaded = Sim::load::<Scene>(&save).unwrap();
    for s in [&mut loaded, &mut fork] {
        let (r, v) = attach(s);
        definition(&snapshot(&r, s, &v), &expected(s, None))?;
    }
    sim.edit(|w| w.query::<&mut Cause>().for_each(|mut c| c.altered = true));
    let mut changed = ring.clone();
    for tick in 51..=54 {
        r.advance(&mut sim, &mut [&mut v], 1, &Settings::default());
        changed.sample_density(Tick(tick), 57344);
        ring.sample_density(Tick(tick), (density(tick) * 65536.0 + 0.5) as u32);
    }
    let actual = snapshot(&r, &sim, &v);
    definition(&actual, &expected(&sim, Some(&changed)))?;
    let older = |rows: Vec<Particle>| {
        rows.into_iter()
            .filter(|p| p.birth <= Tick(50))
            .collect::<Vec<_>>()
    };
    ensure!(
        older(expected(&sim, Some(&changed))) == older(expected(&sim, Some(&ring))),
        "old births changed after correction"
    );
    ensure!(
        expected(&sim, Some(&changed)) != expected(&sim, Some(&ring)),
        "corrected births not exercised"
    );
    Ok(())
}
#[test]
fn law6_density_history_restores_and_only_new_births_change() {
    history(0).unwrap();
}
#[cfg(debug_assertions)]
#[test]
fn seeded_current_density_for_old_births_is_refused() {
    refused(history(1), "particle definition");
}

fn replacement(seed: bool) -> Check {
    let mut s = Sim::new::<Scene>(5, 1, Identity::default()).unwrap();
    if seed {
        s.edit(|w| w.query::<&mut Cause>().for_each(|mut c| c.altered = true));
    }
    let (mut r, mut v) = attach(&mut s);
    for _ in 0..54 {
        r.advance(&mut s, &mut [&mut v], 1, &Settings::default());
    }
    let rows = snapshot(&r, &s, &v);
    let births: Vec<_> = rows
        .iter()
        .filter_map(|(_, _, p)| p.map(|p| p.2 .0))
        .collect();
    ensure!(
        births.iter().all(|&birth| birth >= Tick(45)),
        "first generation survived second replacement"
    );
    ensure!(
        births.iter().any(|&birth| birth < Tick(52))
            && births.iter().any(|&birth| birth >= Tick(52)),
        "second and third generations both visible"
    );
    definition(&rows, &expected(&s, None))
}
#[test]
fn law6_second_replacement_drops_the_first_generation() {
    replacement(false).unwrap();
}
#[cfg(debug_assertions)]
#[test]
fn seeded_retained_first_generation_is_refused() {
    refused(replacement(true), "first generation survived");
}
