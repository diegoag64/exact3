use exact_scene::{Revision, Rows, Side, Snapshot, Table};
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// A node's identity as a host holds it: its id and its generation. A host asks one thing
/// of it, whether a node is the one it held or another.
pub type Handle = (u32, u32);

/// The canonical form of identity (LLP 1190 C10). Each host names a handle by the ordinal
/// of its first appearance, in display order within a turn and in turn order within a
/// session, and never forgets one. Every reference to a node is read through the handle
/// held for its id, and no generation is compared as a number.
///
/// Two engines that keep and remake different nodes differ here: a node one remakes and
/// the other keeps takes a new ordinal on one side, a generation changed on a kept node
/// is a new handle, and a handle published again for another node reads as its old
/// ordinal.
///
/// An input may name a node by its id alone, so one thing more is read of the numbers: a
/// handle whose id an earlier handle held is read with that handle's ordinal beside it
/// (`id of`). An engine that gives a new node a retired id and one that gives it an id of
/// its own then differ, as they do to a caller that kept the old id.
///
/// A control may name an id no scene has shown, which a host follows to nothing and may
/// keep. Such an id is read by an ordinal of its own kind, of its first naming, so two
/// references to one such id read as one and two to two ids as two; and the first handle
/// a scene shows under it is read with that ordinal beside it (`named unseen`).
///
/// Let through by design: which unused number a mount takes.
///
/// The limit: siblings mounted in one turn that are alike in every row and unnamed take
/// each other's ordinals when two engines mount them in exchanged order, so the scenes of
/// that turn read as agreeing. What an input to either then does is compared as any
/// turn's is.
#[derive(Clone, Default)]
pub struct Identities {
    ordinals: BTreeMap<Handle, u32>,
    /// The handle last read for each id.
    held: BTreeMap<u32, Handle>,
    /// The handle last read under each handle's own id, and each handle that took an id
    /// another held, by ordinal.
    of_id: BTreeMap<u32, Handle>,
    reused: BTreeMap<u32, u32>,
    /// Each id a control named before any scene showed it, by the ordinal of its first
    /// naming, and each handle first shown under such an id, by ordinal.
    unseen: BTreeMap<u32, u32>,
    named: BTreeMap<u32, u32>,
    /// The handles of the last scene read, in display order.
    shown: Vec<Handle>,
    /// What a seed makes this host read in place of a handle.
    read_as: BTreeMap<Handle, Handle>,
    pub seed: Seed,
    /// How many times the seed acted.
    pub acted: usize,
}

/// One defect in what a host reads of its scene's handles, and nothing else: each is a
/// difference of identity alone, which the canonical form refuses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Seed {
    #[default]
    None,
    /// A node this engine keeps is read as made again, under an id of its own.
    Remade,
    /// A node this engine makes in place of one it removes in the same turn is read as
    /// the node removed.
    Kept,
    /// A node this engine keeps is read at the next generation.
    Renumbered,
    /// A node this engine makes is read as a handle retired in an earlier turn.
    Republished,
    /// A node this engine makes is read under an id retired in an earlier turn, at a
    /// generation that id never had.
    Reused,
}

impl Identities {
    /// Read one scene's handles, in display order.
    fn read(&mut self, mut handles: Vec<Handle>, ids: &[u32]) {
        self.seeded(&handles);
        for (handle, id) in handles.iter_mut().zip(ids) {
            *handle = self.read_as.get(handle).copied().unwrap_or(*handle);
            let next = self.ordinals.len() as u32 + 1;
            if !self.ordinals.contains_key(handle) {
                self.ordinals.insert(*handle, next);
                if let Some(before) = self.of_id.get(&handle.0) {
                    self.reused.insert(next, self.ordinals[before]);
                }
            }
            self.of_id.insert(handle.0, *handle);
            if let Some(unseen) = self.unseen.get(id).filter(|_| !self.held.contains_key(id)) {
                self.named.insert(self.ordinals[handle], *unseen);
            }
            self.held.insert(*id, *handle);
        }
        self.shown = handles;
    }

    fn seeded(&mut self, handles: &[Handle]) {
        if self.seed == Seed::None || self.acted > 0 || self.shown.is_empty() {
            return;
        }
        let read = |h: &Handle| self.read_as.get(h).copied().unwrap_or(*h);
        let now: BTreeSet<Handle> = handles.iter().map(read).collect();
        let kept = handles.iter().find(|h| self.shown.contains(&read(h)));
        let made = handles
            .iter()
            .find(|h| !self.ordinals.contains_key(&read(h)));
        let gone = |earlier: bool| {
            (self.ordinals.keys())
                .find(|h| !now.contains(*h) && self.shown.contains(*h) != earlier)
                .copied()
        };
        let change = match self.seed {
            Seed::None => None,
            Seed::Remade => kept.map(|h| (*h, (u32::MAX - h.0, 1))),
            Seed::Renumbered => kept.map(|h| (*h, (h.0, h.1 + 1))),
            Seed::Kept => made.zip(gone(false)).map(|(h, old)| (*h, old)),
            Seed::Republished => made.zip(gone(true)).map(|(h, old)| (*h, old)),
            Seed::Reused => (made.zip(gone(true))).map(|(h, old)| (*h, (old.0, u32::MAX - h.1))),
        };
        if let Some((from, to)) = change {
            self.read_as.insert(from, to);
            self.acted += 1;
        }
    }

    /// Read one scene given as its handles alone, in display order.
    pub fn show(&mut self, handles: &[Handle]) {
        let ids: Vec<u32> = handles.iter().map(|handle| handle.0).collect();
        self.read(handles.to_vec(), &ids);
    }

    /// The ordinal of the handle held for `id`; 0 for an id no scene has shown.
    pub fn get(&self, id: u32) -> u32 {
        (self.held.get(&id)).map_or(0, |handle| self.ordinals[handle])
    }

    /// The ordinal of the handle an input names: its node as a revision showed it. 0 for a
    /// handle this host was never given.
    pub fn shown(&self, id: u32, generation: u32) -> u32 {
        let handle = (id, generation);
        let handle = self.read_as.get(&handle).unwrap_or(&handle);
        self.ordinals.get(handle).copied().unwrap_or(0)
    }

    /// The ordinal of the handle that held `id`'s id before the handle held for it now.
    fn id_of(&self, id: u32) -> Option<u32> {
        self.reused.get(&self.get(id)).copied()
    }

    /// The ordinal of its own kind that names `id`, which no scene has shown: that of its
    /// first naming.
    fn unseen(&mut self, id: u32) -> u32 {
        let next = self.unseen.len() as u32 + 1;
        *self.unseen.entry(id).or_insert(next)
    }

    /// Each id by the ordinal of the handle held for it.
    pub fn map(&self) -> BTreeMap<u32, u32> {
        (self.held.iter())
            .map(|(id, handle)| (*id, self.ordinals[handle]))
            .collect()
    }
}

/// Each scene's handles by the ordinal of their first appearance in `scenes`, each beside
/// the ordinal of the handle that held its id before it, where one did: what a host and a
/// caller that keeps a bare id can tell of two runs whose numbers differ. Two ids no
/// handle held read alike, whichever numbers they are; an id taken again reads apart
/// from an id of its own.
pub fn ordinals(scenes: &[Vec<Handle>]) -> Vec<Vec<(u32, Option<u32>)>> {
    let mut identities = Identities::default();
    (scenes.iter())
        .map(|handles| {
            identities.show(handles);
            let read = |handle: &Handle| (identities.get(handle.0), identities.id_of(handle.0));
            handles.iter().map(read).collect()
        })
        .collect()
}

/// The laws of a handle, held of one engine alone at each revision its host applies
/// (LLP 1190 C10). They are what a host may rely on, whichever engine made the scene:
///
/// - a generation is never zero;
/// - a held id keeps its generation, never goes back, and takes a greater one only as a
///   whole scene or beside the removal of the node it held, which is the scene snapshot's
///   own rule (`exact_scene::Snapshot::apply`, LLP 1172.023.000 R5);
/// - a retired handle is never published again in the session, and an id that returns
///   takes a generation above every one it held (LLP 1172.023.000 R2).
#[derive(Clone, Default)]
pub struct Laws {
    document: (u64, u32),
    held: BTreeMap<u32, u32>,
    retired: BTreeSet<Handle>,
    /// The greatest generation each id has held.
    last: BTreeMap<u32, u32>,
}

/// One defect in what an engine publishes, made in the revision its host is given; each
/// breaks one law.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Break {
    /// A new node is published at generation zero.
    Zero,
    /// A kept node's record states the next generation, and nothing removes the node.
    Renumbered,
    /// A kept node's record states the generation before.
    WentBack,
    /// A new node is published as a retired handle.
    Republished,
    /// A new node is published under a retired id, at a generation below the one that id
    /// held and never retired.
    Returned,
    /// A whole scene sent after the first states a kept node at the next generation,
    /// which a whole scene may, and every later revision states it so: the scene sent in
    /// place of a refused revision then holds another handle than that revision gave.
    Replaced,
    /// A node first published in a revision its host refuses is stated at the next
    /// generation, there and in every later revision: each revision applies, the same
    /// nodes are kept and made, and the same calls give other handles.
    Scheduled,
}

impl Break {
    /// Whether every later revision states the handle as the defect made it.
    pub fn lasts(self) -> bool {
        matches!(self, Break::Replaced | Break::Scheduled)
    }
}

/// The handles of a scene as its engine numbers them, in display order.
pub fn handles(snapshot: &Snapshot) -> Vec<Handle> {
    let mut pending: Vec<_> = snapshot.tables().roots.into_iter().rev().collect();
    let mut handles = Vec::new();
    while let Some(id) = pending.pop() {
        let item = snapshot.item(id).expect("applied live node");
        handles.push((id, item.node.generation));
        pending.extend(item.children.iter().rev().copied());
    }
    handles
}

impl Laws {
    fn removed(revision: &Revision) -> impl Iterator<Item = Handle> + '_ {
        (revision.removals.iter())
            .filter(|r| r.table == Table::Node as u32)
            .map(|r| (r.key as u32, (r.key >> 32) as u32))
    }

    /// The law `revision` breaks on what this host holds, if any. Nothing is changed.
    pub fn broken(&self, revision: &Revision) -> Option<String> {
        let h = &revision.header;
        let same = (h.session, h.generation) == self.document;
        let (whole, removed) = (h.whole != 0, Self::removed(revision).collect::<Vec<_>>());
        for n in &revision.nodes {
            let (id, at) = (n.node, n.generation);
            if at == 0 {
                return Some(format!("node {id} is published at generation zero"));
            }
            match self.held.get(&id).filter(|_| same) {
                Some(&held) if at == held => {}
                Some(&held) if at < held => {
                    return Some(format!(
                        "node {id} goes back from generation {held} to {at}"
                    ));
                }
                Some(&held) if !whole && !removed.contains(&(id, held)) => {
                    return Some(format!(
                        "node {id} changes generation from {held} to {at} and is not removed"
                    ));
                }
                _ if same && self.retired.contains(&(id, at)) => {
                    return Some(format!(
                        "node {id} generation {at} was retired and is published again"
                    ));
                }
                None if same && self.last.get(&id).is_some_and(|last| at <= *last) => {
                    return Some(format!(
                        "node {id} returns at generation {at}, not above the {} it held",
                        self.last[&id]
                    ));
                }
                _ => {}
            }
        }
        None
    }

    /// Whether this host holds `id` at `generation`.
    pub fn holds(&self, id: u32, generation: u32) -> bool {
        self.held.get(&id) == Some(&generation)
    }

    /// Hold what an applied revision leaves.
    pub fn apply(&mut self, revision: &Revision) {
        let h = &revision.header;
        if (h.session, h.generation) != self.document {
            // A node's records never outlive its document generation (LLP 1172.023.000 R2).
            *self = Self {
                document: (h.session, h.generation),
                ..Self::default()
            };
        }
        let gone: Vec<Handle> = if h.whole != 0 {
            std::mem::take(&mut self.held).into_iter().collect()
        } else {
            Self::removed(revision).collect()
        };
        for (id, generation) in gone {
            if self.held.get(&id).is_none_or(|held| *held == generation) {
                self.held.remove(&id);
            }
            self.retired.insert((id, generation));
        }
        for n in &revision.nodes {
            if let Some(old) = self.held.insert(n.node, n.generation) {
                if old != n.generation {
                    self.retired.insert((n.node, old));
                }
            }
            self.retired.remove(&(n.node, n.generation));
            let last = self.last.entry(n.node).or_default();
            *last = (*last).max(n.generation);
        }
    }

    /// Make `seed`'s defect in `revision` where it can be made; whether it was.
    pub fn seed(&self, seed: Break, revision: &mut Revision) -> bool {
        self.seed_in(seed, revision, false).is_some()
    }

    /// Make `seed`'s defect in `revision`, which its host will refuse where `refused`:
    /// the handle the engine gave and the one stated in its place.
    pub fn seed_in(
        &self,
        seed: Break,
        revision: &mut Revision,
        refused: bool,
    ) -> Option<(Handle, Handle)> {
        let whole = revision.header.whole != 0;
        let retired = self.retired.iter().next().copied();
        let below = |h: &&Handle| h.1 > 1 && !self.retired.contains(&(h.0, h.1 - 1));
        let returned = self.retired.iter().find(below).map(|h| (h.0, h.1 - 1));
        for n in &mut revision.nodes {
            let held = self.held.get(&n.node).copied();
            let made = match (seed, held) {
                (Break::Zero, None) => Some((n.node, 0)),
                (Break::Renumbered, Some(g)) if !whole => Some((n.node, g + 1)),
                (Break::WentBack, Some(g)) if g > 1 => Some((n.node, g - 1)),
                (Break::Republished, None) => retired,
                (Break::Returned, None) => returned,
                (Break::Replaced, Some(g)) if whole => Some((n.node, g + 1)),
                (Break::Scheduled, None) if refused => Some((n.node, n.generation + 1)),
                _ => None,
            };
            if let Some(stated) = made {
                let given = (n.node, n.generation);
                (n.node, n.generation) = stated;
                return Some((given, stated));
            }
        }
        None
    }

    /// State each handle of `revision` as a lasting defect made it: its record and its
    /// removal.
    pub fn restate(stated: &BTreeMap<Handle, Handle>, revision: &mut Revision) {
        for n in &mut revision.nodes {
            if let Some(to) = stated.get(&(n.node, n.generation)) {
                (n.node, n.generation) = *to;
            }
        }
        let nodes = (revision.removals.iter_mut()).filter(|r| r.table == Table::Node as u32);
        for r in nodes {
            if let Some(to) = stated.get(&(r.key as u32, (r.key >> 32) as u32)) {
                r.key = u64::from(to.1) << 32 | u64::from(to.0);
            }
        }
    }
}

type Fields = BTreeMap<(u32, String), Value>;

#[derive(PartialEq)]
pub struct Scene {
    pub count: usize,
    pub geometry: Fields,
    pub properties: Fields,
}

impl Scene {
    pub fn read(snapshot: &Snapshot, identities: &mut Identities) -> Self {
        let tables = snapshot.tables();
        let handles = handles(snapshot);
        let ids: Vec<u32> = handles.iter().map(|handle| handle.0).collect();
        identities.read(handles, &ids);
        let mut scene = Self {
            count: tables.items.len(),
            geometry: Fields::new(),
            properties: Fields::new(),
        };
        let ids = |ids: Vec<u32>| {
            ids.into_iter()
                .map(|id| identities.get(id))
                .collect::<Vec<_>>()
        };
        scene
            .properties
            .insert((0, "roots".into()), serde_json::json!(ids(tables.roots)));
        for item in tables.items {
            let exact_scene::Node {
                node,
                // A node's generation is half of its handle, which `node` is read by.
                generation: _,
                kind,
                flags,
                x,
                y,
                width,
                height,
                // Snapshot::tables gives the decoded children separately.
                children_count: _,
                children_offset: _,
            } = item.node;
            let before = identities.id_of(node);
            let node = identities.get(node);
            if let Some(unseen) = identities.named.get(&node) {
                let row = (node, "named unseen".into());
                scene.properties.insert(row, (*unseen).into());
            }
            for (name, value) in [("kind", kind), ("flags", flags)] {
                scene.properties.insert((node, name.into()), value.into());
            }
            if let Some(before) = before {
                scene
                    .properties
                    .insert((node, "id of".into()), before.into());
            }
            scene.properties.insert(
                (node, "children".into()),
                serde_json::json!(ids(item.children)),
            );
            for (name, value) in [("x", x), ("y", y), ("width", width), ("height", height)] {
                scene.geometry.insert((node, name.into()), value.into());
            }
        }
        // The includer lists the side tables: each build knows its own scene catalogue.
        super::sides(&mut scene, identities, tables.sides);
        scene
    }

    /// The nodes that are not containers: each text and field, whose size the host
    /// measured.
    pub fn measured(&self) -> usize {
        let leaf = |((_, name), kind): &(&(u32, String), &Value)| name == "kind" && **kind != 0;
        self.properties.iter().filter(leaf).count()
    }

    /// The first property that differs; the failure tests that include this file ask for
    /// none.
    #[allow(dead_code)]
    pub fn first_difference(&self, reference: &Self) -> Option<String> {
        self.differences(reference).into_iter().next()
    }

    /// Every property that differs, in key order.
    pub fn differences(&self, reference: &Self) -> Vec<String> {
        fields(&self.properties, &reference.properties)
    }
}

pub fn add<R: Side + Serialize>(scene: &mut Scene, identities: &mut Identities, rows: Rows<R>) {
    // In the order of the nodes that hold the rows, which is each host's own display
    // order: an id no scene has shown is numbered by its first naming.
    let mut rows: Vec<_> = rows.into_iter().collect();
    if R::BY_NODE {
        rows.sort_by_key(|(key, _)| identities.get(*key as u32));
    }
    for (key, (row, text)) in rows {
        let (node, name) = if R::BY_NODE {
            let node = identities.get(key as u32);
            assert_ne!(node, 0, "{} row has no retained node", R::TABLE.name());
            (node, R::TABLE.name().to_owned())
        } else {
            (0, format!("{}[{key}]", R::TABLE.name()))
        };
        let mut record = serde_json::to_value(row).unwrap();
        let dimensions: &[&str] = match R::TABLE.name() {
            "TextStyle" => &["baseline"],
            "ClipRect" => &["x", "y", "width", "height"],
            _ => &[],
        };
        for &field in dimensions {
            // Typography adds baseline to the extended record only.
            let Some(measurement) = record.as_object_mut().unwrap().remove(field) else {
                continue;
            };
            let label = if field == "baseline" {
                "text baseline".into()
            } else {
                format!("clip {field}")
            };
            scene.geometry.insert((node, label), measurement);
        }
        // The fields that name a node (`scene/tables/scene.json`).
        let references: &[&str] = match R::TABLE.name() {
            "Chrome" => &["node", "header", "scroll"],
            "DialogPart" | "SnapArea" => &["node", "owner"],
            "Invocation" => &["node", "target"],
            _ => &["node", "outlet"],
        };
        for &field in references {
            if let Some(value) = record.get_mut(field) {
                let id = u32::try_from(value.as_u64().unwrap()).unwrap();
                let normalized = identities.get(id);
                // A control may name a node no scene has shown, which a host follows to
                // nothing and may keep: it is read by an ordinal of its own kind.
                let unshown = matches!(field, "owner" | "target") && normalized == 0 && id != 0;
                assert!(
                    id == 0 || normalized != 0 || unshown,
                    "{}.{field} has no retained node",
                    R::TABLE.name()
                );
                *value = if unshown {
                    format!("unseen {}", identities.unseen(id)).into()
                } else {
                    normalized.into()
                };
            }
        }
        scene
            .properties
            .insert((node, name), serde_json::json!([record, text]));
    }
}

fn fields(core: &Fields, reference: &Fields) -> Vec<String> {
    // Compare the keys as well as the values so added and missing fields both count.
    let keys: std::collections::BTreeSet<_> = core
        .keys()
        .chain(reference.keys())
        .filter(|key| core.get(*key) != reference.get(*key))
        .collect();
    keys.into_iter()
        .map(|key @ (node, property)| {
            if matches!(property.as_str(), "Paint" | "TextColour") {
                // Keep exact side-row equality and name the first differing component.
                let record = |v: &Value| v.get(0)?.as_object().cloned();
                if let Some((a, b)) = core
                    .get(key)
                    .and_then(record)
                    .zip(reference.get(key).and_then(record))
                {
                    if let Some(k) = a.keys().find(|k| a.get(*k) != b.get(*k)) {
                        return format!(
                            "node {node} {property}.{k}: core {}, interim {}",
                            shown(a.get(k)),
                            shown(b.get(k))
                        );
                    }
                }
            }
            format!(
                "node {node} {property}: core {}, interim {}",
                shown(core.get(key)),
                shown(reference.get(key)),
            )
        })
        .collect()
}

fn shown(value: Option<&Value>) -> String {
    value.map_or_else(|| "<absent>".into(), ToString::to_string)
}
