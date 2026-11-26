use super::*;
use exact_game_core::{
    math::{Pose, Vec3},
    Entity, Owner,
};

pub const GAPS: &[(u64, &[u64])] = &[(0, &[5]), (0, &[1]), (0, &[9]), (0, &[8, 5]), (2, &[5])];

fn pose(x: u64) -> Pose {
    Pose {
        translation: Vec3::new(x as f32, 0.0, 0.0),
        ..Pose::IDENTITY
    }
}

pub fn gap(
    boundary: u64,
    targets: &[u64],
    present_each: bool,
    mut before_refill: impl FnMut(&mut Ring),
) -> Vec<u32> {
    let mut words = Vec::new();
    let table = Table::build(
        &[Named::new(
            "gap",
            Effect::burst(1).life(6).world().definition(),
        )],
        60,
        1,
    )
    .unwrap();
    let owner = Owner::Entity(Entity {
        index: 1,
        generation: 0,
    });
    let mut ring = Ring::new(6);
    ring.sample(Tick(0), Tick(0), pose(0), 0, false);
    ring.sample(Tick(boundary), Tick(0), pose(0), 0, false);
    ring.sample(Tick(10), Tick(boundary), pose(10 - boundary), 65536, false);
    for (index, &target) in targets.iter().enumerate() {
        assert_eq!(ring.restore(Some(Tick(target))), Restored::Retained);
        if !present_each && index + 1 < targets.len() {
            continue;
        }
        before_refill(&mut ring);
        ring.sample(
            Tick(target),
            Tick(target),
            pose(target - boundary),
            65536,
            false,
        );
        let mut readings = Vec::new();
        let mut expected = Vec::new();
        for birth in target.saturating_sub(5)..=target {
            let look = Emit::burst(Id(0)).at(Tick(birth));
            let particles = Particles {
                effect: table.effect(Id(0)).unwrap(),
                look: &look.now,
                owner: &owner,
                pose: pose(target - boundary),
                ring: Some(&ring),
                dimensions: 3,
            };
            for phase in [0, 128, 255] {
                let actual = particles
                    .at(
                        0,
                        Time {
                            tick: Tick(target),
                            phase,
                        },
                    )
                    .unwrap()
                    .map(|p| p.position);
                words.extend(actual.map_or([u32::MAX; 3], |p| {
                    [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()]
                }));
                readings.push((birth, phase, actual));
                expected.push((
                    birth,
                    phase,
                    (birth > boundary).then(|| pose(birth - boundary).translation),
                ));
            }
        }
        assert_eq!(
            readings, expected,
            "gap births at {target}, boundary {boundary}"
        );
    }
    words
}

fn base_bytes(payload: Vec<[u8; 48]>) -> [u8; 64] {
    payload
        .into_iter()
        .flatten()
        .take(64)
        .collect::<Vec<_>>()
        .try_into()
        .unwrap()
}

pub fn expiry(mut before_read: impl FnMut(&mut Ring, &mut TrailPoints)) {
    for life in [36, 288] {
        let mut ring = Ring::new(life);
        let mut trail = TrailPoints::new(TrailEffect::points(3).life(life));
        let expires = 50 + u64::from(life) + 16 + 1;
        for tick in 50..=(expires + 1).max(200) {
            ring.sample(Tick(tick), Tick(tick - 1), pose(tick), 65536, false);
            trail.sample(Tick(tick), pose(tick), false);
            before_read(&mut ring, &mut trail);
            assert_eq!(ring.earliest_restore(), Tick(50.max(tick - 16)));
            assert_eq!(trail.earliest_restore(), ring.earliest_restore());
            for (kind, base, payload) in [
                ("ring", ring.base(), ring.payload()),
                ("trail", trail.base(), trail.payload()),
            ] {
                let bytes = payload.len() * 48;
                let raw_base = base_bytes(payload);
                if tick < expires {
                    assert_eq!(
                        base.unwrap().tick,
                        Tick(50),
                        "base must serve allowed restores"
                    );
                    assert_eq!(raw_base, base.unwrap().payload());
                } else {
                    assert!(base.is_none(), "{kind} base expires at {expires}");
                    assert_eq!(raw_base, [0; 64], "expired base payload");
                }
                if tick == expires - 1 || tick == expires {
                    eprintln!(
                        "{kind} life={life} tick={tick} payload_bytes={bytes} valid_base_bytes={}",
                        if base.is_some() { 64 } else { 0 }
                    );
                }
            }
            if life == 36 && tick == 200 {
                assert_eq!(ring.earliest_restore(), Tick(184));
            }
        }
        let horizon = ring.earliest_restore();
        assert_eq!(ring.restore(Some(horizon)), Restored::Retained);
        assert_eq!(trail.restore(Some(horizon)), Restored::Retained);
        ring.sample(horizon, horizon, pose(999), 0, false);
        trail.sample(horizon, pose(999), true);
        assert!(ring.base().is_none());
        assert!(trail.base().is_none());
        assert_eq!(ring.earliest_restore(), horizon);
        assert_eq!(trail.earliest_restore(), horizon);
        for target in [Some(Tick(50)), None] {
            assert_eq!(ring.restore(target), Restored::Reset);
            assert_eq!(trail.restore(target), Restored::Reset);
            ring.sample(Tick(50), Tick(50), pose(50), 65536, false);
            trail.sample(Tick(50), pose(50), false);
            assert_eq!(ring.base().unwrap().tick, Tick(50));
            assert_eq!(trail.base().unwrap().tick, Tick(50));
            assert_eq!(ring.earliest_restore(), Tick(50));
            assert_eq!(trail.earliest_restore(), Tick(50));
        }
    }
}
