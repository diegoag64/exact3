//! One checkpoint's observation of each host, and the class of their difference.
//!
pub use super::coordinate::Difference;
use super::scene::{Identities, Scene};
use exact_scene::Snapshot;
use std::collections::BTreeMap;

pub struct Observation {
    /// The host took a revision at this checkpoint.
    pub published: bool,
    pub scene: Scene,
    /// Each authored string that `Find` resolves, to its normalised node.
    pub finds: BTreeMap<String, u32>,
    /// For each control, by normalised node: points on and around its frame in this
    /// host's own scene, each with the normalised node a hit there selects.
    pub controls: BTreeMap<u32, Vec<((f32, f32), u32)>>,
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
            let (w, h) = (item.node.width, item.node.height);
            // The centre, each corner and edge midpoint, and one layout unit either
            // side of each edge, which is where a neighbour shares it.
            let u = 1. / 64.;
            let xs = [x - u, x, x + u, x + w / 2., x + w - u, x + w, x + w + u];
            let ys = [y - u, y, y + u, y + h / 2., y + h - u, y + h, y + h + u];
            let points = xs
                .iter()
                .flat_map(|&px| ys.iter().map(move |&py| (px, py)))
                .map(|at| (at, hit(snapshot, &ids, at)))
                .collect();
            controls.insert(ids[&node], points);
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

pub fn classify(core: &Observation, interim: &Observation) -> Difference {
    let mut d = Difference::scene(&core.scene, &interim.scene);
    let note = |slot: &mut Option<String>, detail: String| {
        slot.get_or_insert(detail);
    };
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
        for (control, points) in &own.controls {
            for (at, selected) in points {
                let there = reference.hit(*at);
                if there != *selected {
                    let detail = format!(
                        "hit at {at:?} around {name} control {control}: {name} selects {selected}, the other host {there}"
                    );
                    note(&mut d.other, detail);
                }
            }
        }
    }
    if core.published != interim.published {
        let name = if core.published { "core" } else { "interim" };
        note(
            &mut d.other,
            format!("publication: only {name} took a revision"),
        );
    }
    d
}

/// Remove only the coordinates already compared from the journal comparison.
pub fn scroll_positions(core: &mut super::Event, interim: &super::Event, found: &mut Difference) {
    use super::Event;
    match (core, interim) {
        (Event::Shown { input: a, .. }, Event::Shown { input: b, .. }) => {
            scroll_positions(a, b, found)
        }
        (
            Event::Scroll {
                position: Some(a), ..
            },
            Event::Scroll {
                position: Some(b), ..
            },
        ) => {
            found.coordinate(|| "scroll offset".into(), a.offset, b.offset);
            found.coordinate(|| "scroll maximum".into(), a.maximum, b.maximum);
            *a = *b;
        }
        _ => {}
    }
}
