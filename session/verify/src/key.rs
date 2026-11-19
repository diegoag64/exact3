//! What the walk reads of a state, and the key it merges states by.
//!
//! The session's checkpoint digests its journal: the inputs from launch, with node ids. That
//! names a path, not a state: two paths to one state have two checkpoints. The walk's key is
//! drawn from the state instead, and is independent of node ids, generations, visit ids,
//! tickets and the order of writes: the URL; the router's entries by order and URL; each
//! state path's last written value but the router's; the outstanding requests as a set; and
//! the shown tree in reading order, each node by depth, kind, flags, role, label and text.
//! It is not shown to determine the engine's state (a resource's kept answer is not in it),
//! so merging by it is not sound (LLP 1172.024 V2).
use exact_scene::{flag, Label, Producer, Snapshot, Tables, Text};
use std::collections::BTreeMap;

/// Outstanding HTTP work by ticket: method, URL, target and body.
pub type Work = BTreeMap<u64, (String, String, String, Vec<u8>)>;

/// A control in reading order: its node, its role, and its accessible name.
#[derive(Clone, Debug, PartialEq)]
pub struct Control {
    pub node: u32,
    pub role: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Observed {
    pub key: u64,
    pub url: String,
    /// The route the scene's entry at the state's URL names, the router's top: its position in
    /// the plan's routes table plus one.
    pub route: Option<u32>,
    pub controls: Vec<Control>,
    /// The controls a press reaches: pressable, enabled and not covered.
    pub presses: Vec<u32>,
    /// The lists and scroll views a scroll reaches: not covered.
    pub scrolls: Vec<u32>,
    /// Why the scene could not be read, when it could not: the state has a URL and a route,
    /// and no controls the walk can see.
    pub unread: Option<String>,
}

/// The tables as a consumer holds them, so that names and roles are read by the scene's own
/// reader.
pub fn snapshot(tables: Tables) -> Result<Snapshot, String> {
    let whole = Producer::new(1, 1)?.walked(tables)?;
    let mut snapshot = Snapshot::default();
    snapshot.apply(&whole.ok_or("the scene published nothing")?)?;
    Ok(snapshot)
}

/// FNV-1a.
pub(crate) fn digest(bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3))
}

pub fn observe(
    url: String,
    shown: Result<Snapshot, String>,
    writes: impl Iterator<Item = (String, String)>,
    work: Work,
    router: &str,
    scrollable: Vec<u32>,
) -> Result<Observed, String> {
    let mut text = format!("url {url}\n");
    let (shown, unread) = match shown {
        Ok(shown) => (shown, None),
        Err(why) => (Snapshot::default(), Some(why)),
    };
    text += &format!("unread {}\n", unread.is_some());
    let at = url.split('#').next().unwrap_or_default();
    let mut route = None;
    for (entry, shown_url) in shown.entries() {
        let (order, presentation) = (entry.order, entry.presentation);
        text += &format!("entry {order} {presentation} {shown_url} {}\n", entry.route);
        if shown_url == at && entry.route != 0 {
            route = Some(entry.route);
        }
    }
    // The router's value names visits by id, which the key does not depend on: the entries
    // above stand for it.
    let mut state = BTreeMap::new();
    state.extend(writes);
    state.remove(router);
    for (slot, value) in &state {
        text += &format!("write {slot} = {value}\n");
    }
    let mut work: Vec<_> = work.into_values().collect();
    work.sort();
    for (method, url, target, body) in work {
        text += &format!("work {method} {url} for {target} {body:?}\n");
    }
    let (mut controls, mut presses) = (vec![], vec![]);
    let read = unread.is_none();
    let scrolls = scrollable.into_iter().filter(|&n| !(read && shown.inert(n))).collect();
    for node in shown.all_reading_order() {
        let n = shown.item(node).ok_or("a node in reading order has no record")?.node;
        let mut depth = 0;
        let mut at = node;
        while let Some(p) = shown.parent(at) {
            (depth, at) = (depth + 1, p);
        }
        let role = shown.role(node).map(|r| format!("{r:?}").to_lowercase());
        let role = role.unwrap_or_else(|| "absent".into());
        let label = shown.row::<Label>(node).map(|(_, l)| l.as_str());
        let shows = shown.row::<Text>(node).map(|(_, t)| t.as_str());
        let inert = shown.inert(node);
        text +=
            &format!("node {depth} {} {} {role} {label:?} {shows:?} {inert}\n", n.kind, n.flags);
        if n.flags & (flag::PRESSABLE | flag::EDITABLE) == 0 || inert {
            continue;
        }
        let name = shown.name(node).unwrap_or_default();
        controls.push(Control { node, role, name });
        if n.flags & flag::PRESSABLE != 0 && shown.takes_input(node) {
            presses.push(node);
        }
    }
    let key = digest(text.as_bytes());
    Ok(Observed { key, url, route, controls, presses, scrolls, unread })
}
