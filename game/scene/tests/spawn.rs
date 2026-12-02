//! Spawning (LLP 1183.004 K22 to K26; §8 lane 3): a prefab with a bounded
//! string, an optional entity, an option of an option and an enum payload as
//! parameters spawns the rows Rust would build; its keyed child under a run-time
//! key has its path's id and rolls as its path; a spawn refused at each check
//! leaves the world as it was; the spawned world's hash survives a save and a
//! load, a checkpoint and a restore, and a replay of a capsule that spawns; keys
//! are found after a load, a restore, a fork and a despawn; a game cannot write
//! a `Key` and a scene cannot name one. Each `seeded_` test is a broken spawn
//! the check named must refuse.

#![cfg(not(target_arch = "wasm32"))]
use crate::probe;

use exact_game_core::data::{encode, fnv1a, Named};
use exact_game_core::math::{Pose, Vec3};
use exact_game_core::{
    Component, Entity, ForkBudget, Game, Identity, RollKey, Sim, Transform, Unstaged, World,
};
#[cfg(debug_assertions)]
use exact_game_scene::{inject, SpawnSeed};
use exact_game_scene::{of, Key, PrefabId, SceneId, SceneWorld, SpawnRefused, Spawned};
use probe::*;

fn at(x: f32, y: f32, z: f32) -> Transform {
    Transform(Pose {
        translation: Vec3::new(x, y, z),
        ..Pose::IDENTITY
    })
}

/// The rows Rust builds for `rich`, with its child under its root.
fn by_hand(w: &mut World, rich: &Rich) -> (Entity, Entity) {
    let label = Label {
        name: rich.name,
        target: rich.at,
        deep: rich.deep,
        mode: rich.mode,
    };
    let root = w.spawn((label, at(1.0, 2.0, 3.0)));
    let child = w.spawn((
        Glow {
            level: 3,
            source: root,
        },
        at(0.0, 1.0, 0.0),
    ));
    w.set_parent(child, Some(root)).unwrap();
    (root, child)
}

/// A prefab of every kind of parameter, spawned after other entities and with
/// one despawned, against the same rows built in Rust: equal saves.
fn rich_check(seed: impl Fn(&mut World)) -> Result<(), String> {
    let (source, digest) = source(TEXT);
    let (mut sim, mut hand) = (start::<0>(&source, digest), start::<0>(&source, digest));
    let made = |w: &mut World| {
        let a = w.spawn(());
        w.spawn(());
        w.despawn(a);
        let target = w.spawn(());
        Rich {
            name: text("lamp"),
            at: Some(target),
            deep: Some(Some(target)),
            mode: Mode::Lit { level: 2, hue: 300 },
        }
    };
    let spawned = sim.edit(|w| {
        seed(w);
        let rich = made(w);
        w.spawn_prefab(RICH, None, &rich)
    });
    let spawned = spawned.map_err(|e| format!("refused: {e}"))?;
    let (root, _) = hand.edit(|w| {
        let rich = made(w);
        by_hand(w, &rich)
    });
    if spawned
        != (Spawned {
            root: Some(root),
            entities: 2,
        })
    {
        return Err(format!("{spawned:?}"));
    }
    for _ in 0..2 {
        if let Some(d) = sim.first_difference(&hand).unwrap() {
            return Err(d.describe(&<probe::G as Game>::registration()));
        }
        sim.step(1);
        hand.step(1);
    }
    Ok(())
}

#[test]
fn a_prefab_of_every_kind_of_parameter_spawns_the_rows_rust_would_build() {
    rich_check(|_| {}).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_spawns_that_skip_misplace_reverse_or_stop_are_refused() {
    use SpawnSeed::*;
    for seed in [
        NodeSkipped,
        ReferenceUnfilled,
        ParameterMisplaced,
        NodesReversed,
        HalfSpawned,
    ] {
        let refused = rich_check(|w| inject(w, seed));
        assert!(refused.is_err(), "{seed:?} spawned Rust's rows");
        println!("{seed:?}: {}", refused.unwrap_err());
    }
}

/// A prefab under a run-time key: its root has the key's id, its child the id
/// of `west/light`, found by that path, and its `Key` rolls as the path does.
fn keyed_check(sim: &mut Sim, rolled: impl Fn(&World, Key) -> u64) -> Result<(), String> {
    sim.edit(|w| {
        let rich = Rich::default();
        let spawned = w.spawn_prefab(RICH, Some("west"), &rich);
        let root = spawned.map_err(|e| e.to_string())?.root.unwrap();
        let child = Entity {
            index: root.index + 1,
            ..root
        };
        let keys = of(w);
        if (keys.keyed("west"), keys.keyed("west/light")) != (Some(root), Some(child)) {
            return Err("the child is not found by its path".into());
        }
        let key = *w.require::<Key>(child);
        if key != Key(fnv1a(b"west/light")) {
            return Err("the child's key is not its path's id".into());
        }
        if rolled(w, key) != w.roll("west/light", "flicker") {
            return Err("the key does not roll as its path".into());
        }
        Ok(())
    })
}

#[test]
fn a_keyed_child_has_its_paths_id_and_rolls_as_its_path() {
    let (source, digest) = source(TEXT);
    let mut sim = start::<0>(&source, digest);
    keyed_check(&mut sim, |w, key| w.roll(key, "flicker")).unwrap();
    // The scene's own keys: a node's, and an include's root and child.
    sim.edit(|w| {
        let keys = of(w);
        for path in ["lamp", "rich.1", "rich.1/light"] {
            assert!(keys.keyed(path).is_some(), "{path}");
        }
        // A prefab spawned with no key writes no `Key`.
        let before = of(w).len();
        w.spawn_prefab(RICH, None, &Rich::default()).unwrap();
        assert_eq!(of(w).len(), before);
    });
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_child_keyed_by_its_suffix_is_refused() {
    let (source, digest) = source(TEXT);
    let mut sim = start::<0>(&source, digest);
    sim.edit(|w| inject(w, SpawnSeed::SuffixKeyed));
    let refused = keyed_check(&mut sim, |w, key| w.roll(key, "flicker"));
    assert_eq!(refused, Err("the child is not found by its path".into()));
}

#[test]
fn seeded_a_key_rolled_as_its_integer_is_refused() {
    let (source, digest) = source(TEXT);
    let mut sim = start::<0>(&source, digest);
    let refused = keyed_check(&mut sim, |w, key| w.roll(key.0, "flicker"));
    assert_eq!(refused, Err("the key does not roll as its path".into()));
    assert_ne!(Key(5).words(), 5u64.words());
}

/// What a refused spawn must leave as it was: the hash, the next handle, the save.
fn state(sim: &mut Sim) -> (u64, Entity, Vec<u8>) {
    let next = sim.edit(|w| w.staging(1).unwrap().entity(0));
    (sim.hash(), next, sim.save())
}

#[test]
fn a_spawn_refused_at_each_check_writes_nothing() {
    let (source, digest) = source(TEXT);
    let mut sim = start::<0>(&source, digest);
    sim.edit(|w| w.spawn_prefab(RICH, Some("west"), &Rich::default()))
        .unwrap();
    let before = state(&mut sim);
    type Spawn = fn(&mut World) -> Result<Spawned, SpawnRefused>;
    let cases: [(&str, Spawn); 8] = [
        ("E0710", |w| {
            w.spawn_prefab(PrefabId::named("none"), None, &Rich::default())
        }),
        ("E0710", |w| w.spawn_scene(SceneId::named("rich"))),
        ("E0711", |w| w.spawn_prefab(RICH, None, &Counted::default())),
        ("E0712", |w| {
            w.spawn_prefab(RICH, Some("west/"), &Rich::default())
        }),
        ("E0712", |w| {
            w.spawn_prefab(RICH, Some("a b"), &Rich::default())
        }),
        ("E0713", |w| {
            w.spawn_prefab(RICH, Some("west"), &Rich::default())
        }),
        ("E0713", |w| w.spawn_scene(ROOM)),
        // A row that does not decode: a count of zero, through a parameter.
        ("E0716", |w| {
            w.spawn_prefab(COUNTED, None, &Counted { n: Positive(0) })
        }),
    ];
    for (code, spawn) in cases {
        let refused = sim.edit(spawn).expect_err(code);
        assert_eq!(refused.0.data.code, code, "{refused}");
        let after = state(&mut sim);
        assert_eq!(after, before, "{code} wrote: {refused}");
    }
    let staged = sim.edit(|w| w.staging(1).unwrap().stage(Key::ID, 0, &encode(&Key(1))));
    assert_eq!(
        staged,
        Err(Unstaged::Column(Key::ID)),
        "a game stages no `Key`"
    );
}

#[test]
fn a_scene_cannot_name_a_key() {
    use exact_game_core::authoring::describe;
    use exact_game_scene_text::{check, Desc};
    let description = describe::<probe::G, Authored>().unwrap();
    let desc = Desc::read(&description.export()).unwrap();
    let text = "scene s\n  entity a\n    Key 5\n";
    let verdict = check(&desc, &[("key.scene".into(), text.into())]);
    let report = verdict.report();
    assert!(
        report.contains("K-not-writable") && report.contains("`Key`"),
        "{report}"
    );
}

#[test]
fn the_spawned_worlds_hash_survives_a_save_a_restore_and_a_replay() {
    use exact_game_replay::{Recorder, Replay};
    let (source, digest) = source(TEXT);
    let mut sim = start::<0>(&source, digest);
    let mut recorder = Recorder::start(&sim, 1).unwrap();
    for _ in 0..6 {
        sim.step(1);
        recorder.observe(&sim).unwrap();
    }
    let late = sim.edit(|w| of(w).keyed("late"));
    assert!(late.is_some(), "the tick spawned under its key");
    let hash = sim.hash();
    let loaded = Sim::load_with::<probe::G>(&sim.save(), &source).unwrap();
    assert_eq!(loaded.hash(), hash, "a load");
    let mut restored = start::<0>(&source, digest);
    restored.hold_confirmation();
    let checkpoint = restored.checkpoint();
    restored.step(4);
    restored.restore(&checkpoint).unwrap();
    restored.step(6);
    assert_eq!(restored.hash(), hash, "a restore");
    let capsule = recorder.finish().unwrap();
    let mut replay =
        Replay::open_with::<probe::G>(&capsule, Identity::default(), &source, &[]).unwrap();
    replay.step_to(exact_game_core::Tick(6)).unwrap();
    assert_eq!(replay.sim().hash(), hash, "a replay");
    println!("spawned world {hash:#018x}");
}

#[test]
fn keys_are_found_after_a_load_a_restore_a_fork_and_a_despawn() {
    let (source, digest) = source(TEXT);
    let mut sim = start::<0>(&source, digest);
    sim.hold_confirmation();
    let west = sim.edit(|w| w.spawn_prefab(RICH, Some("west"), &Rich::default()));
    let west = west.unwrap().root.unwrap();
    let found = |sim: &mut Sim| sim.edit(|w| (of(w).keyed("west"), of(w).keyed("lamp")));
    let lamp = found(&mut sim).1.unwrap();
    let mut loaded = Sim::load_with::<probe::G>(&sim.save(), &source).unwrap();
    assert_eq!(found(&mut loaded), (Some(west), Some(lamp)), "after a load");
    let checkpoint = sim.checkpoint();
    sim.edit(|w| assert!(w.despawn(west)));
    assert_eq!(found(&mut sim), (None, Some(lamp)), "after a despawn");
    let mut fork = sim
        .fork(ForkBudget {
            ticks: 10,
            bytes: 0,
        })
        .unwrap();
    assert_eq!(found(&mut fork), (None, Some(lamp)), "in a fork");
    sim.restore(&checkpoint).unwrap();
    assert_eq!(found(&mut sim), (Some(west), Some(lamp)), "after a restore");
}

#[test]
fn a_spawn_makes_entities_in_node_order_with_parents_set() {
    let (source, digest) = source(TEXT);
    let mut sim = start::<0>(&source, digest);
    sim.edit(|w| {
        let keys = of(w);
        let (lamp, root, light) = (
            keys.keyed("lamp").unwrap(),
            keys.keyed("rich.1").unwrap(),
            keys.keyed("rich.1/light").unwrap(),
        );
        assert_eq!([lamp.index, root.index, light.index], [0, 1, 2]);
        assert_eq!(w.parent(light), Some(root));
        assert_eq!(w.require::<Glow>(lamp).source, lamp);
        assert_eq!(w.require::<Glow>(light).source, root);
        let label = *w.require::<Label>(root);
        assert_eq!(label.target, Some(lamp));
        assert_eq!(label.deep, Some(None));
        assert_eq!((label.name.as_str(), label.mode), ("one", Mode::Dim(4)));
        assert_eq!(Label::NAME, "spawn.Label");
    });
}
