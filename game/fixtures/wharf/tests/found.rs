//! What writing Wharf found in the physics, as tests. An ignored test fails today
//! and names the defect; the others pin what a game may rely on.
use exact_game_core::*;
use exact_game_physics_2d::{self as physics, Velocity2D, FLAG_ASLEEP};
use exact_game_wharf::{Args, Crate, Wharf, WharfGame, IDENTITY};

fn press(sim: &mut Sim, action: &str) {
    let at = sim.tick();
    let kind = InputKind::Pressed(action.into());
    sim.input(InputEvent {
        at,
        player: Player(0),
        kind,
    })
    .unwrap();
}

/// A run with two crates dropped and asleep on the pier.
fn settled() -> Sim {
    let mut sim = Sim::new::<WharfGame>(Args::default(), 1, IDENTITY).unwrap();
    for _ in 0..2 {
        press(&mut sim, "drop");
        sim.step(1);
        sim.input(InputEvent {
            at: sim.tick(),
            player: Player(0),
            kind: InputKind::Released("drop".into()),
        })
        .unwrap();
        sim.step(150);
    }
    sim
}

fn sleepers(sim: &Sim) -> Vec<Entity> {
    let held = sim.world().resource::<Wharf>().held;
    let mut out = Vec::new();
    sim.world()
        .query::<(&Crate, &Velocity2D)>()
        .for_each_entity(|e, (_, v)| {
            if Some(e) != held && v.flags & FLAG_ASLEEP != 0 {
                out.push(e);
            }
        });
    out
}

#[test]
#[ignore = "a pose written back unchanged is taken as an edit: it wakes the body and every body it touches (the RewritesResting seed: six crates awake, 24 constraint rows a tick, at rest)"]
fn an_unchanged_pose_write_leaves_a_sleeper_asleep() {
    let mut sim = settled();
    let asleep = sleepers(&sim);
    assert_eq!(asleep.len(), 2);
    sim.edit(|w| {
        let pose = *w.require::<Transform>(asleep[0]);
        w.insert(asleep[0], pose);
    });
    sim.step(1);
    assert_eq!(sleepers(&sim), asleep, "an unchanged pose woke the stack");
}

/// Contacts are published by collider: a game finds a body as the collider's parent.
#[test]
fn published_contacts_name_colliders_whose_parents_are_the_bodies() {
    let mut sim = Sim::new::<WharfGame>(Args::default(), 1, IDENTITY).unwrap();
    press(&mut sim, "drop");
    let mut seen = Vec::new();
    for _ in 0..120 {
        sim.step(1);
        let contacts = sim
            .world()
            .resource::<physics::PublishedContacts>()
            .0
            .clone();
        seen.extend(contacts.iter().map(|c| (c.low, c.high, c.phase)));
    }
    assert!(!seen.is_empty(), "the crate lands");
    let w = sim.world();
    for (low, high, _) in seen {
        for e in [low, high] {
            assert!(w.get::<Crate>(e).is_none(), "a contact named a body root");
            assert!(
                w.parent(e).is_some(),
                "a contact's collider has its body as parent"
            );
        }
    }
}
