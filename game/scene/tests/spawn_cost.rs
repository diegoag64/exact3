//! A spawn's cost laws (LLP 1183.004 §7; LLP 1177.010 W10), at 1,000 and 8,000,
//! each bound stated before the run:
//!
//! - A scene of n lantern instances (the running example): entities made equal
//!   its nodes; rows decoded equal its rows; bytes assembled equal its resolved
//!   literal bytes and eight a reference; no byte is converted, no parameter
//!   encoded and no key hashed (a scene's ids are baked); the next lookup reads
//!   the n rows of `Key` the spawn wrote and inserts n keys.
//! - A prefab of n keyed children spawned under a key: as a scene, and its
//!   parameters encoded once, with each parameter field's bytes spliced at its
//!   hole; key bytes hashed equal the key's length and, for each child, one and
//!   its relative path's.
//! - At rest: a lookup in a tick after the spawn, with nothing changed, reads no
//!   row of `Key`, rebuilds nothing and reads no part of the bundle; after a
//!   despawn of a keyed entity, it reads that one row.
//! - No spawn converts a byte: its own count of conversion is zero, and the
//!   world's `Scenes` holds the resolve's counts unchanged.
//! - A one-node prefab's staging makes and walks two directory cells, one page
//!   of its one column, in a world of 1,000 live entities and of 8,000, with
//!   the next handle fresh or a high free index.
//!
//! Each seeded excess is refused by the law it breaks.

#![cfg(not(target_arch = "wasm32"))]
#![cfg(debug_assertions)]

use crate::probe;

use exact_game_core::authoring::describe;
use exact_game_core::data::encode;
use exact_game_core::{Component, Content, Fault, Game, Identity, Input, Registration, Sim, World};
use exact_game_lantern_field::authored::Authored as LfAuthored;
use exact_game_lantern_field::{Args, LanternField};
use exact_game_scene::{
    inject, of, resolve, work, NoParams, PrefabId, SceneId, SceneWorld, Scenes, Source, SpawnSeed,
    SpawnWork,
};
use exact_game_scene_text::{bake, check, Desc};

const SIZES: [usize; 2] = [1_000, 8_000];

/// Lantern Field's registration, and nothing spawned at its start.
struct Lf;
impl Game for Lf {
    type Args = Args;
    fn registration() -> Registration {
        exact_game_scene::register(LanternField::registration())
            .supplied::<Scenes>(resolve::<LfAuthored>)
    }
    fn setup(_: &mut World, _: &Args) {}
    fn tick(_: &mut World, _: &Input, _: &Args) {}
}

/// Lantern Field's content with a scene of `n` lanterns, started.
fn lanterns(n: usize) -> Sim {
    let dir = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../fixtures/lantern-field/content"
    );
    let mut text = std::fs::read_to_string(format!("{dir}/field.scene")).unwrap();
    text += "\nscene big\n";
    for i in 0..n {
        text += &format!("  use lantern lantern.{i} {{ at: ({i}, 0, 0) }}\n");
    }
    let description = describe::<Lf, LfAuthored>().unwrap();
    let desc = Desc::read(&description.export()).unwrap();
    let verdict = check(&desc, &[("big.scene".into(), text)]);
    assert_eq!(verdict.report(), "");
    let source = Content::default();
    let digest = source.add(encode(&bake(&desc, &verdict).unwrap()));
    let starts = [(Scenes::ID, digest)];
    Sim::new_with::<Lf>(Args::default(), 1, Identity::default(), &source, &starts).unwrap()
}

/// What a part's rows assemble to: its resolved literals and eight bytes an
/// entity hole, with `params` bytes for its parameter holes.
fn assembled(scenes: &Scenes, part: usize, params: u64) -> u64 {
    let p = &scenes.bundle().parts[part];
    let literal: usize = (0..p.rows.len())
        .map(|r| scenes.literal(part, r).len())
        .sum();
    let entities = p
        .holes
        .iter()
        .filter(|h| !matches!(h.source, Source::Param(_)));
    literal as u64 + 8 * entities.count() as u64 + params
}

fn delta(a: SpawnWork, b: SpawnWork) -> SpawnWork {
    SpawnWork {
        entities: b.entities - a.entities,
        rows: b.rows - a.rows,
        assembled: b.assembled - a.assembled,
        encoded: b.encoded - a.encoded,
        converted: b.converted - a.converted,
        hashed: b.hashed - a.hashed,
        visited: b.visited - a.visited,
        inserts: b.inserts - a.inserts,
        rebuilds: b.rebuilds - a.rebuilds,
    }
}

/// The scene law and the law at rest, at `n` lanterns.
fn scene_law(n: usize, seed: Option<SpawnSeed>) -> Result<(), String> {
    let mut sim = lanterns(n);
    let scenes = sim.world().resource::<Scenes>().clone();
    let big = scenes.part(SceneId::named("big").0).unwrap();
    let rows = scenes.bundle().parts[big].rows.len() as u64;
    let expected = SpawnWork {
        entities: n as u64,
        rows,
        assembled: assembled(&scenes, big, 0),
        visited: n as u64,
        inserts: n as u64,
        ..SpawnWork::default()
    };
    let resolved = scenes.work();
    let at_rest = seed.filter(|s| *s == SpawnSeed::RebuildEveryLookup);
    let (spawned, now) = sim.edit(|w| {
        if let Some(seed) = seed.filter(|_| at_rest.is_none()) {
            inject(w, seed);
        }
        of(w);
        let before = work(w);
        w.spawn_scene(SceneId::named("big")).unwrap();
        assert!(of(w).keyed(&format!("lantern.{}", n - 1)).is_some());
        (delta(before, work(w)), w.resource::<Scenes>().work())
    });
    if spawned != expected || now != resolved {
        return Err(format!("{n}: spawned {spawned:?}, expected {expected:?}"));
    }
    sim.step(1);
    let rest = sim.edit(|w| {
        if let Some(seed) = at_rest {
            inject(w, seed);
        }
        let before = work(w);
        assert!(of(w).keyed("lantern.0").is_some());
        delta(before, work(w))
    });
    if rest != SpawnWork::default() || sim.world().resource::<Scenes>().work() != resolved {
        return Err(format!("{n}: a lookup at rest did {rest:?}"));
    }
    let gone = sim.edit(|w| {
        let lantern = of(w).keyed("lantern.7").unwrap();
        w.despawn(lantern);
        let before = work(w);
        assert!(of(w).keyed("lantern.7").is_none());
        delta(before, work(w))
    });
    let one = SpawnWork {
        visited: 1,
        ..SpawnWork::default()
    };
    if gone != one {
        return Err(format!("{n}: a lookup after a despawn did {gone:?}"));
    }
    Ok(())
}

#[test]
fn a_scene_spawn_does_work_in_proportion_to_its_part_and_none_at_rest() {
    for n in SIZES {
        scene_law(n, None).unwrap();
    }
}

#[test]
fn seeded_a_part_decoded_for_each_node_and_an_index_rebuilt_at_rest_are_refused() {
    let whole = scene_law(1_000, Some(SpawnSeed::PartPerNode)).expect_err("rows");
    assert!(whole.contains("spawned"), "{whole}");
    let converted = scene_law(1_000, Some(SpawnSeed::ConvertsPart)).expect_err("converted");
    let spawned = converted.split("expected").next().unwrap();
    assert!(!spawned.contains("converted: 0,"), "{converted}");
    let rebuilt = scene_law(1_000, Some(SpawnSeed::RebuildEveryLookup)).expect_err("index");
    assert!(rebuilt.contains("at rest"), "{rebuilt}");
    println!("{whole}\n{rebuilt}");
}

/// A prefab with `n` keyed children under its root, spawned under a key.
fn prefab_law(n: usize, seed: Option<SpawnSeed>) -> Result<(), String> {
    use probe::*;
    let mut text = String::from(
        "prefab wide(Rich)\n  entity\n    Label { name: $name, target: $at, deep: $deep, mode: $mode }\n",
    );
    for i in 0..n {
        text += &format!("    entity c.{i}\n      Glow {{ level: 1, source: @ }}\n");
    }
    let (source, digest) = source(&text);
    let mut sim = start::<0>(&source, digest);
    let scenes = sim.world().resource::<Scenes>().clone();
    let wide = PrefabId::named("wide");
    let part = scenes.part(wide.0).unwrap();
    let rich = Rich {
        name: text_of("abcdefgh"),
        at: None,
        deep: Some(None),
        mode: Mode::Lit { level: 1, hue: 2 },
    };
    let params = encode(&rich).len() as u64;
    let paths: usize = (0..n).map(|i| 1 + format!("c.{i}").len()).sum();
    let expected = SpawnWork {
        entities: n as u64 + 1,
        rows: n as u64 + 1,
        assembled: assembled(&scenes, part, params),
        encoded: 1,
        hashed: (4 + paths) as u64,
        visited: n as u64 + 1,
        inserts: n as u64 + 1,
        ..SpawnWork::default()
    };
    let resolved = scenes.work();
    let (spawned, now) = sim.edit(|w| {
        if let Some(seed) = seed {
            inject(w, seed);
        }
        of(w);
        let before = work(w);
        w.spawn_prefab(wide, Some("west"), &rich).unwrap();
        assert!(of(w).keyed(&format!("west/c.{}", n - 1)).is_some());
        (delta(before, work(w)), w.resource::<Scenes>().work())
    });
    match spawned == expected && now == resolved {
        true => Ok(()),
        false => Err(format!("{n}: spawned {spawned:?}, expected {expected:?}")),
    }
}

fn text_of(s: &str) -> exact_game_core::data::Str<8> {
    probe::text(s)
}

#[test]
fn a_prefab_spawn_encodes_its_parameters_once_and_hashes_each_path_once() {
    for n in SIZES {
        prefab_law(n, None).unwrap();
    }
}

#[test]
fn seeded_parameters_encoded_for_each_row_are_refused() {
    let refused = prefab_law(1_000, Some(SpawnSeed::ParamsPerRow)).expect_err("encoded");
    assert!(refused.contains("encoded: 1002"), "{refused}");
}

#[test]
fn seeded_a_spawn_that_converts_its_part_is_refused() {
    let refused = prefab_law(1_000, Some(SpawnSeed::ConvertsPart)).expect_err("converted");
    let spawned = refused.split("expected").next().unwrap();
    assert!(!spawned.contains("converted: 0,"), "{refused}");
    println!("{refused}");
}

/// Directory cells a one-node prefab's staging made and walked, in a world of
/// `live` entities; with `high`, the next handle is a free index near the end.
fn staged_cells(live: usize, high: bool, fault: Option<Fault>) -> u64 {
    let (source, digest) =
        probe::source("prefab dot\n  entity\n    Glow { level: 1, source: @ }\n");
    let mut sim = probe::start::<0>(&source, digest);
    let free = sim.edit(|w| {
        let made: Vec<_> = (0..live).map(|_| w.spawn(())).collect();
        high.then(|| w.despawn(made[live - 2]));
        w.staging(1).unwrap().entity(0).index
    });
    assert!(free as usize >= live - 2);
    if let Some(fault) = fault {
        sim.inject(fault);
    }
    let before = sim.counters().staged_cells();
    sim.edit(|w| {
        w.spawn_prefab(PrefabId::named("dot"), None, &NoParams)
            .unwrap()
    });
    sim.counters().staged_cells() - before
}

#[test]
fn a_spawns_staging_is_as_long_as_its_batch_whatever_the_entity_space() {
    for live in SIZES {
        for high in [false, true] {
            assert_eq!(
                staged_cells(live, high, None),
                2,
                "{live} live, high {high}"
            );
        }
    }
}

#[test]
fn seeded_a_staging_kept_by_entity_index_is_refused() {
    let small = staged_cells(SIZES[0], false, Some(Fault::StagedByIndex));
    let large = staged_cells(SIZES[1], true, Some(Fault::StagedByIndex));
    println!("by index: {small} cells at 1,000, {large} at 8,000");
    assert!(small != 2 && large != 2 && large > small);
}
