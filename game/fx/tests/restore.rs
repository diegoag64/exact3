mod common;
use exact_game_core::*;
use exact_game_fx::{Effect, Emit, Id, Named, Particle, Particles, Table, Time};

#[derive(Clone, Copy, PartialEq, Data)]
pub struct Cause {
    born: u64,
    changed: u64,
}
components! { saved: [Cause], }
struct GameFx;
impl Game for GameFx {
    type Args = ();
    fn registration() -> Registration {
        Registration::new().list(list()).list(exact_game_fx::list())
    }
    fn setup(w: &mut World, _: &()) {
        for _ in 0..3 {
            w.spawn(Cause {
                born: 40,
                changed: 45,
            });
        }
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Cause>(w, |entity, cause, out| {
            let look = match entity.index {
                0 => Emit::burst(Id(0)).at(Tick(cause.born)),
                1 => Emit::stream(Id(1)),
                _ => Emit::stream(Id(1)).since(Tick(cause.changed)).earlier(
                    Emit::stream(Id(1))
                        .since(Tick(cause.born))
                        .until(Tick(cause.changed)),
                ),
            };
            out.look(look);
        });
    }
}
fn reported(sim: &mut Sim) -> (Vec<[u8; 96]>, Vec<Particle>) {
    sim.present(&Settings::default());
    let table = Table::build(
        &[
            Named::new("burst", Effect::burst(24).life(36).definition()),
            Named::new("stream", Effect::rate(40.0).life(36).definition()),
        ],
        60,
        1,
    )
    .unwrap();
    let mut payloads = Vec::new();
    let mut reports = Vec::new();
    for index in 0..3 {
        let owner = Owner::Entity(Entity {
            index,
            generation: 0,
        });
        let look = sim.looks().row::<Emit>(&owner).unwrap().0;
        for generation in look.earlier.iter().chain(std::iter::once(&look.now)) {
            payloads.push(generation.payload(&owner, None).unwrap());
            let p = Particles {
                effect: table.effect(generation.effect).unwrap(),
                look: generation,
                owner: &owner,
                pose: math::Pose::IDENTITY,
                ring: None,
                dimensions: 3,
            };
            for slot in 0..p.effect.slots {
                if let Some(particle) = p
                    .at(
                        slot,
                        Time {
                            tick: sim.tick(),
                            phase: 128,
                        },
                    )
                    .unwrap()
                {
                    reports.push(particle);
                }
            }
        }
    }
    (payloads, reports)
}
#[test]
fn law6_restore_load_and_fork_redeclare_identical_particles_and_payloads() {
    let mut sim = Sim::new::<GameFx>((), 9, Identity::default()).unwrap();
    sim.hold_confirmation();
    sim.advance(50, &Settings::default());
    let check = sim.checkpoint();
    let save = sim.save();
    let continuous = reported(&mut sim);
    let mut loaded = Sim::load::<GameFx>(&save).unwrap();
    let mut forked = sim
        .fork(ForkBudget {
            ticks: 10,
            bytes: u64::MAX,
        })
        .unwrap();
    sim.advance(10, &Settings::default());
    sim.restore(&check).unwrap();
    assert_eq!(reported(&mut sim), continuous);
    assert_eq!(reported(&mut loaded), continuous);
    assert_eq!(reported(&mut forked), continuous);
}
#[test]
fn law6_only_the_current_and_one_earlier_generation_survive() {
    let first = Emit::stream(Id(0)).since(Tick(1)).until(Tick(10));
    let second = Emit::stream(Id(1))
        .since(Tick(10))
        .until(Tick(20))
        .earlier(first);
    let third = Emit::stream(Id(2)).since(Tick(20)).earlier(second);
    assert_eq!(third.earlier.unwrap().effect, Id(1));
    assert_eq!(third.now.effect, Id(2));
}

#[test]
fn law6_world_births_survive_restore_and_new_histories_use_the_current_pose() {
    use exact_game_fx::Ring;
    let table = Table::build(
        &[Named::new(
            "world",
            Effect::rate(600.0).life(36).world().definition(),
        )],
        60,
        1,
    )
    .unwrap();
    let who = common::owner();
    let look = Emit::stream(Id(0)).density(39936.0 / 65536.0);
    let pose = |t: u64| math::Pose {
        translation: math::Vec3::new((t * t) as f32 / 1000.0, 0.0, 0.0),
        ..math::Pose::IDENTITY
    };
    let density = |t: u64| 65536 - t.min(50) as u32 * 512;
    let mut continuous = Ring::new(36);
    for t in 0..=50 {
        continuous.sample(
            Tick(t),
            Tick(t.saturating_sub(1)),
            pose(t),
            density(t),
            false,
        );
    }
    let mut restored = continuous.clone();
    for t in 51..=60 {
        restored.sample(Tick(t), Tick(t - 1), pose(t), density(t), false);
    }
    restored.restore(Some(Tick(50)));
    let report = |ring: Option<&Ring>, tick: u64| {
        let particles = Particles {
            effect: table.effect(Id(0)).unwrap(),
            look: &look.now,
            owner: &who,
            pose: pose(tick),
            ring,
            dimensions: 3,
        };
        (0..particles.effect.slots)
            .map(|slot| {
                particles
                    .at(
                        slot,
                        Time {
                            tick: Tick(tick),
                            phase: 0,
                        },
                    )
                    .unwrap()
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(report(Some(&restored), 50), report(Some(&continuous), 50));
    for p in report(None, 50).into_iter().flatten() {
        assert_eq!(p.position, pose(50).translation);
    }
    for t in 51..=54 {
        continuous.sample(Tick(t), Tick(t - 1), pose(t), density(t), false);
    }
    restored.sample(Tick(54), Tick(50), pose(54), density(54), false);
    for (line, exact) in report(Some(&restored), 54)
        .into_iter()
        .zip(report(Some(&continuous), 54))
    {
        match (line, exact) {
            (Some(a), Some(b)) if a.birth < Tick(50) || (a.birth == Tick(50) && a.phase == 0) => {
                assert_eq!(a, b)
            }
            (Some(a), Some(b)) => assert!((a.position - b.position).length() <= 0.0041),
            (None, None) => (),
            _ => panic!("admission changed across the restore"),
        }
    }
}
