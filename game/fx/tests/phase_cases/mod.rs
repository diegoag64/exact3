use super::*;
use exact_game_core::{
    math::{Pose, Vec3},
    Entity, Owner,
};

fn pose(x: u64) -> Pose {
    Pose {
        translation: Vec3::new(x as f32, 0.0, 0.0),
        ..Pose::IDENTITY
    }
}
fn particle(
    ring: &Ring,
    life: u32,
    birth: u64,
    phase: u8,
    read: u64,
    fallback: u64,
) -> Option<f32> {
    let table = Table::build(
        &[Named::new(
            "phase",
            Effect::burst(1).life(life).world().definition(),
        )],
        60,
        1,
    )
    .unwrap();
    let look = Emit::burst(Id(0)).at(Tick(birth)).phase(phase);
    Particles {
        effect: table.effect(Id(0)).unwrap(),
        look: &look.now,
        owner: &Owner::Entity(Entity {
            index: 1,
            generation: 0,
        }),
        pose: pose(fallback),
        ring: Some(ring),
        dimensions: 3,
    }
    .at(
        0,
        Time {
            tick: Tick(read),
            phase: 0,
        },
    )
    .unwrap()
    .map(|p| p.position.x)
}

pub fn fractional_base(mut perturb: impl FnMut(&mut Ring)) {
    let mut ring = Ring::new(36);
    for t in 50..=102 {
        ring.sample(Tick(t), Tick(t.saturating_sub(1)), pose(t), 65536, false);
    }
    perturb(&mut ring);
    assert_eq!(ring.earliest_restore(), Tick(86));
    let mut restored = ring.clone();
    assert_eq!(restored.restore(Some(Tick(86))), Restored::Retained);
    let reading = particle(&restored, 36, 49, 128, 85, 86);
    eprintln!("fractional base at horizon 86: {reading:?}; expected Some(50)");
    assert_eq!(reading, Some(50.0));
    assert!(ring.base().is_some());
    ring.sample(Tick(103), Tick(102), pose(103), 65536, false);
    assert_eq!(ring.earliest_restore(), Tick(87));
    assert!(ring.base().is_none());
    ring.restore(Some(Tick(87)));
    assert_eq!(particle(&ring, 36, 49, 255, 86, 87), None);
}

pub fn unchanged_restore(mut perturb: impl FnMut(&mut Ring)) {
    let mut ring = Ring::new(6);
    ring.sample(Tick(0), Tick(0), pose(0), 0, false);
    ring.sample(Tick(10), Tick(0), pose(10), 65536, false);
    ring.restore(Some(Tick(8)));
    ring.sample(Tick(8), Tick(8), pose(0), 0, false);
    ring.restore(Some(Tick(5)));
    perturb(&mut ring);
    ring.sample(Tick(5), Tick(5), pose(5), 65536, false);
    let reading = particle(&ring, 6, 3, 0, 5, 5);
    eprintln!("unchanged sample then restore: {reading:?}; expected Some(3)");
    assert_eq!(reading, Some(3.0));
}
