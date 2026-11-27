//! One checkpoint's observation of each host, and the class of their difference.
//!
//! `geometry` means every compared table, test identifier lookup and handler probe is
//! equal and only frames differ, and no frame difference changes which node a hit at a
//! control's centre selects. Anything else is `other`.
use super::scene::{Identities, Scene};
use exact_scene::Snapshot;
use std::collections::BTreeMap;

pub struct Observation {
    /// The host took a revision at this checkpoint.
    pub published: bool,
    pub scene: Scene,
    /// Each authored string that `Find` resolves, to its normalised node.
    pub finds: BTreeMap<String, u32>,
    /// For each control, by normalised node: its centre and the normalised node a hit
    /// there selects, in this host's own scene.
    pub controls: BTreeMap<u32, ((f32, f32), u32)>,
    /// What pressing and typing into each node does on a fresh boot, by normalised node;
    /// probed once, at boot.
    pub handlers: BTreeMap<(u32, &'static str), String>,
    pub snapshot: Snapshot,
    pub identities: BTreeMap<u32, u32>,
}

impl Observation {
    pub fn read(
        published: bool,
        snapshot: &Snapshot,
        identities: &mut Identities,
        finds: BTreeMap<String, u32>,
    ) -> Self {
        let scene = Scene::read(snapshot, identities);
        let ids = identities.map();
        let mut controls = BTreeMap::new();
        let tables = snapshot.tables();
        let mut origin = BTreeMap::<u32, (f32, f32)>::new();
        let mut pending: Vec<_> = tables.roots.iter().map(|&r| (r, (0., 0.))).collect();
        while let Some((id, (px, py))) = pending.pop() {
            let item = snapshot.item(id).expect("applied live node");
            let at = (px + item.node.x, py + item.node.y);
            origin.insert(id, at);
            pending.extend(item.children.iter().map(|&c| (c, at)));
        }
        for item in &tables.items {
            let node = item.node.node;
            if !snapshot.takes_input(node) {
                continue;
            }
            let (x, y) = origin[&node];
            let centre = (x + item.node.width / 2., y + item.node.height / 2.);
            let hit = hit(snapshot, &ids, centre);
            controls.insert(ids[&node], (centre, hit));
        }
        Self {
            published,
            scene,
            finds,
            controls,
            handlers: BTreeMap::new(),
            snapshot: snapshot.clone(),
            identities: ids,
        }
    }

    /// The normalised node a hit at `at` selects in this host's scene; 0 for none.
    pub fn hit(&self, at: (f32, f32)) -> u32 {
        hit(&self.snapshot, &self.identities, at)
    }
}

fn hit(snapshot: &Snapshot, ids: &BTreeMap<u32, u32>, (x, y): (f32, f32)) -> u32 {
    snapshot
        .hit(x, y, &|_| (0., 0.))
        .map_or(0, |n| ids.get(&n).copied().unwrap_or(u32::MAX))
}

/// The two kinds of difference one checkpoint can show.
#[derive(Debug, Default, PartialEq)]
pub struct Difference {
    pub geometry: Option<String>,
    pub other: Option<String>,
}

/// Classify one checkpoint. `before` is each host's previous observation, which decides
/// whether a revision only one host published changed nothing but geometry.
pub fn classify(core: &Observation, interim: &Observation, before: [&Scene; 2]) -> Difference {
    let mut d = Difference::default();
    let note = |slot: &mut Option<String>, detail: String| {
        slot.get_or_insert(detail);
    };
    if let Some(detail) = core.scene.first_difference(&interim.scene) {
        note(&mut d.other, detail);
    }
    if core.scene.count != interim.scene.count {
        let (a, b) = (core.scene.count, interim.scene.count);
        note(&mut d.other, format!("node count: core {a}, interim {b}"));
    }
    for name in core.finds.keys().chain(interim.finds.keys()) {
        let (a, b) = (core.finds.get(name), interim.finds.get(name));
        if a != b {
            note(
                &mut d.other,
                format!("Find {name:?}: core {a:?}, interim {b:?}"),
            );
        }
    }
    for key in core.handlers.keys().chain(interim.handlers.keys()) {
        let (a, b) = (core.handlers.get(key), interim.handlers.get(key));
        if a != b {
            let (node, input) = key;
            let detail = format!("handler probe {input} at node {node}: core {a:?}, interim {b:?}");
            note(&mut d.other, detail);
        }
    }
    for (name, own, reference) in [("core", core, interim), ("interim", interim, core)] {
        for (control, (centre, selected)) in &own.controls {
            let there = reference.hit(*centre);
            if there != *selected {
                let detail = format!(
                    "hit at {name} control {control}'s centre {centre:?}: {name} selects {selected}, the other host {there}"
                );
                note(&mut d.other, detail);
            }
        }
    }
    if core.published != interim.published {
        let (name, side, previous) = if core.published {
            ("core", core, before[0])
        } else {
            ("interim", interim, before[1])
        };
        let only_frames = side.scene.first_difference(previous).is_none()
            && side.scene.first_geometry(previous).is_some();
        let detail = format!("publication: only {name} took a revision");
        note(
            if only_frames {
                &mut d.geometry
            } else {
                &mut d.other
            },
            detail,
        );
    }
    if let Some(detail) = core.scene.first_geometry(&interim.scene) {
        note(&mut d.geometry, detail);
    }
    d
}
