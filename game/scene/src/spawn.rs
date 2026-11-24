//! Spawning a scene or a prefab as one transaction (LLP 1183.004 K22, K23).
//!
//! Everything is checked before the first write: the part, the parameter
//! record, the run-time key, each key path unused, room in the entity space.
//! Every row is assembled in scratch from its resolved literal, the parameters
//! Rust encoded once and the handles the allocator gives next, and decoded into
//! staging apart from the world, where a row that does not decode refuses the
//! spawn. Then the entities are made in node order, their rows installed by node
//! and then by column, each keyed node's [`Key`] written and parents set in node
//! order. Nothing after the first write can refuse, so all of a part's entities
//! exist, or none do.

use crate::bundle::Source;
use crate::keys::{refreshed, Index, Keyed, SpawnSeed};
use crate::refusal as no;
use crate::resolve::why;
use crate::{Key, Scenes};
use exact_game_core::data::refusal::Fragment;
use exact_game_core::data::{fnv1a, Bytes, Named, Reader, Shape, Writer};
use exact_game_core::engine::{self, EngineKey};
use exact_game_core::{Data, Entity, Unstaged, World};

/// A scene by its name's id: `SceneId::named("field")`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SceneId(pub u64);

/// A prefab by its name's id: `PrefabId::named("moth")`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrefabId(pub u64);

impl SceneId {
    pub const fn named(name: &str) -> SceneId {
        SceneId(fnv1a(name.as_bytes()))
    }
}

impl PrefabId {
    pub const fn named(name: &str) -> PrefabId {
        PrefabId(fnv1a(name.as_bytes()))
    }
}

/// A prefab's parameter record: a record the game lists for tools (K6).
pub trait Params: Data + Named {}
impl<T: Data + Named> Params for T {}

/// The parameters of a prefab that declares none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
#[data(name = "exact.scene.no_params")]
pub struct NoParams;

/// What a spawn made: a prefab's root, and how many entities.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spawned {
    pub root: Option<Entity>,
    pub entities: u32,
}

/// Why a spawn made nothing: a sentence in development, a code and its
/// arguments in a delivery.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpawnRefused(pub Fragment);

#[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
impl std::fmt::Display for SpawnRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

/// Spawning from the world's [`Scenes`] (K21).
pub trait SceneWorld {
    /// Makes every entity of a scene, keyed by its paths. Refused, with nothing
    /// written: no scene of that id; a key path an entity holds; no room.
    fn spawn_scene(&mut self, scene: SceneId) -> Result<Spawned, SpawnRefused>;
    /// Makes a prefab's entities with its parameters, its root keyed `key` and
    /// its keyed children under it; with no key, none is keyed. Refused, with
    /// nothing written, as a scene, and: a `P` that is not the prefab's record;
    /// a key that is not a path (`wall.west`, `a/b.2`); a row that does not
    /// decode with these parameters (a string over a component's capacity).
    fn spawn_prefab<P: Params>(
        &mut self,
        prefab: PrefabId,
        key: Option<&str>,
        params: &P,
    ) -> Result<Spawned, SpawnRefused>;
}

impl SceneWorld for World {
    fn spawn_scene(&mut self, scene: SceneId) -> Result<Spawned, SpawnRefused> {
        spawn(self, scene.0, None, None)
    }

    fn spawn_prefab<P: Params>(
        &mut self,
        prefab: PrefabId,
        key: Option<&str>,
        params: &P,
    ) -> Result<Spawned, SpawnRefused> {
        let given = fnv1a(P::NAME.as_bytes());
        spawn(self, prefab.0, key, Some((given, &|w| params.encode(w))))
    }
}

const NO_PARAMS: u64 = fnv1a(NoParams::NAME.as_bytes());
const NOBODY: Entity = Entity {
    index: 0,
    generation: 0,
};

/// A row converted again from its carried schema: a seeded spawn's excess work.
fn converted(index: &Index, schema: &crate::Schema, row: &Writer) {
    let shape = Shape::decode(&mut Reader::new(&schema.shape)).expect("a resolved schema");
    let (mut from, mut out) = (Reader::new(row.as_bytes()), Writer::new());
    let to = &mut Bytes::Write(&mut out);
    let _ = shape.convert(&shape, &mut from, &[], to, &mut Vec::new());
    index.count(|w| w.converted += out.as_bytes().len() as u64);
}

/// The FNV-1a of `bytes` continued from `hash`: a path hashed in pieces is the
/// path's id, and no string is built.
fn continued(hash: u64, bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .fold(hash, |h, b| (h ^ *b as u64).wrapping_mul(0x100_0000_01b3))
}

/// Whether `text` is a path by K2's production: keys of `.`-joined segments,
/// each an identifier or digits, joined by `/`; within its ceilings.
fn is_path(text: &str) -> bool {
    let segment = |s: &str| {
        let ident = s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
        (ident || !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())) && s.len() <= 256
    };
    let key = |k: &str| k.split('.').count() <= 16 && k.split('.').all(segment);
    text.split('/').count() <= 33 && text.split('/').all(key)
}

type Encode<'a> = &'a dyn Fn(&mut Writer);

fn refused<T>(f: Fragment) -> Result<T, SpawnRefused> {
    Err(SpawnRefused(f))
}

/// Spawns with the key index out of its capability, read with no lookup.
fn spawn(w: &mut World, id: u64, key: Option<&str>, params: Option<(u64, Encode)>) -> Spawn {
    let writer = refreshed(w);
    let index = std::mem::take(&mut w.capability_mut::<Keyed>().index);
    let spawned = spawn_with(w, &index, writer, id, (key, params));
    w.capability_mut::<Keyed>().index = index;
    spawned
}

type Spawn = Result<Spawned, SpawnRefused>;

fn spawn_with(
    w: &mut World,
    index: &Index,
    writer: EngineKey,
    id: u64,
    (key, params): (Option<&str>, Option<(u64, Encode)>),
) -> Spawn {
    let scenes = w.resource::<Scenes>().clone();
    let prefab = params.is_some();
    let found = scenes.part(id);
    let Some(p) = found.filter(|p| scenes.bundle().parts[*p].prefab == prefab) else {
        return refused(no::spawn_part(id, if prefab { "prefab" } else { "scene" }));
    };
    let part = &scenes.bundle().parts[p];
    let wants = [part.params, NO_PARAMS][(part.params == 0) as usize];
    if let Some((given, _)) = params.filter(|(given, _)| *given != wants) {
        return refused(no::spawn_params(id, wants, given));
    }
    if let Some(key) = key.filter(|k| !is_path(k)) {
        return refused(no::spawn_key(key.to_owned()));
    }
    let seeded = |seed| index.seeded(seed);
    // Each keyed node's id, in node order (K4).
    let mut keys: Vec<(u32, u64)> = Vec::new();
    match (prefab, key) {
        (false, _) => keys.extend(
            (0..)
                .zip(&part.nodes)
                .filter_map(|(i, n)| Some((i, n.key?))),
        ),
        (true, Some(key)) => {
            let root = continued(0xcbf2_9ce4_8422_2325, key.as_bytes());
            keys.push((0, root));
            for kp in &part.paths {
                let prefix = match seeded(SpawnSeed::SuffixKeyed) {
                    true => 0xcbf2_9ce4_8422_2325,
                    false => continued(root, b"/"),
                };
                keys.push((kp.node, continued(prefix, &kp.path)));
            }
            let paths: usize = part.paths.iter().map(|kp| 1 + kp.path.len()).sum();
            index.count(|w| w.hashed += (key.len() + paths) as u64);
        }
        (true, None) => {}
    }
    let mut ids: Vec<u64> = keys.iter().map(|k| k.1).collect();
    exact_game_core::data::shared_sort_by_key(&mut ids, |k| *k);
    let twice = ids.windows(2).find(|k| k[0] == k[1]).map(|k| k[0]);
    if let Some(used) = twice.or_else(|| ids.iter().copied().find(|k| index.has(*k))) {
        return refused(no::spawn_key_used(id, used));
    }
    let n = part.nodes.len() as u32;
    let n = n - n / 2 * seeded(SpawnSeed::HalfSpawned) as u32;
    let reversed = seeded(SpawnSeed::NodesReversed);
    let ordinal = |node: usize| [node, n as usize - 1 - node][reversed as usize] as u32;
    // The parameters, encoded once, and each field's span in them.
    let (mut encoded, mut spans) = (Writer::new(), Vec::new());
    let encode = |to: &mut Writer| {
        if let Some((_, encode)) = params {
            index.count(|w| w.encoded += 1);
            to.clear();
            encode(to);
        }
    };
    encode(&mut encoded);
    let mut r = Reader::new(encoded.as_bytes());
    for (tag, shape) in scenes.fields(p) {
        let start = r.position();
        shape.skip(&mut r).expect("the record of the prefab's id");
        spans.push((*tag, start, r.position()));
    }
    let Some(mut staging) = w.staging(n) else {
        return refused(no::spawn_room(id, n));
    };
    let mut row = Writer::new();
    for (i, node) in part.nodes.iter().enumerate().take(n as usize) {
        if seeded(SpawnSeed::NodeSkipped) && i == 1 {
            continue;
        }
        let again = 0..part.rows.len() * seeded(SpawnSeed::PartPerNode) as usize;
        let rows = node.first as usize..node.first as usize + node.count as usize;
        for (r, own) in rows.map(|r| (r, true)).chain(again.map(|r| (r, false))) {
            if index.seeded(SpawnSeed::ParamsPerRow) {
                encode(&mut encoded);
            }
            let entity = |node: u32| staging.entity(ordinal(node as usize));
            row.clear();
            scenes.assemble(p, r, &mut row, |source, out| match source {
                Source::Node(_) | Source::Root if index.seeded(SpawnSeed::ReferenceUnfilled) => {
                    NOBODY.encode(out)
                }
                Source::Node(node) => entity(node).encode(out),
                Source::Root => entity(0).encode(out),
                Source::Param(tag) => {
                    let mut at = spans
                        .iter()
                        .position(|s| s.0 == tag)
                        .expect("a checked field");
                    if index.seeded(SpawnSeed::ParameterMisplaced) {
                        at = (at + 1) % spans.len();
                    }
                    out.raw(&encoded.as_bytes()[spans[at].1..spans[at].2]);
                }
            });
            let made = row.as_bytes().len() as u64;
            index.count(|w| (w.rows, w.assembled) = (w.rows + 1, w.assembled + made));
            let schema = &scenes.bundle().schemas[part.rows[r].column as usize];
            let column = schema.id;
            if index.seeded(SpawnSeed::ConvertsPart) {
                converted(index, schema, &row);
            }
            if own {
                staging
                    .stage(column, ordinal(i), row.as_bytes())
                    .or_else(|e| match e {
                        Unstaged::Column(c) => refused(no::spawn_column(id, c)),
                        Unstaged::Row(e) => refused(no::spawn_row(id, i as u32, column, why(&e))),
                    })?;
            }
        }
    }
    // Nothing below refuses.
    let handles = staging.commit();
    index.count(|w| w.entities += n as u64);
    let entity = |node: usize| handles[ordinal(node) as usize];
    for &(node, key) in keys.iter().filter(|k| k.0 < n) {
        engine::insert(w, &writer, entity(node as usize), Key(key));
    }
    for (i, node) in part.nodes.iter().enumerate().take(n as usize) {
        if let Some(parent) = (node.parent != u32::MAX).then(|| entity(node.parent as usize)) {
            let made = w.set_parent(entity(i), Some(parent));
            made.expect("a parent made before its child, and a nesting has no cycle");
        }
    }
    let root = prefab.then(|| entity(0));
    Ok(Spawned { root, entities: n })
}
