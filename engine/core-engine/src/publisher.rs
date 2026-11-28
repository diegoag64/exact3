//! Revisions built from what changed (LLP 1190 C9.2). A delta carries the nodes and side
//! rows the turn rebuilt and the rows it removed, against the revision the host
//! acknowledged; a whole revision carries the projection. Nothing is compared or copied
//! beyond what the delta names. The shown snapshot, which input acceptance reads, applies
//! the deltas when it is read.
use exact_scene::{each_side, Header, Item, Removal, Revision, Side, Sides, Snapshot, Table};
use exact_scene::{Tables, Visit};
use std::cell::{Ref, RefCell};

/// Deltas published and not yet applied to the shown snapshot, at most.
const BEHIND: usize = 64;

pub(super) struct Publisher {
    session: u64,
    generation: u32,
    revision: u64,
    /// The revision the host acknowledged; zero when the next is whole.
    acknowledged: u64,
    flight: Option<u64>,
    shown: RefCell<(Snapshot, Vec<Revision>)>,
    /// Seed: the next change is refused as an encoding failure.
    #[cfg(test)]
    pub refuse: bool,
}

/// What a revision carries beyond the roots.
pub(super) struct Change<'a> {
    pub items: Vec<&'a Item>,
    pub rows: Sides,
    pub removals: Vec<Removal>,
}

impl Publisher {
    pub fn new(session: u64, generation: u32) -> Result<Self, String> {
        if session == 0 || generation == 0 {
            return Err("session or generation is zero; supply nonzero identities".into());
        }
        Ok(Self {
            session,
            generation,
            revision: 0,
            acknowledged: 0,
            flight: None,
            shown: RefCell::new((Snapshot::default(), Vec::new())),
            #[cfg(test)]
            refuse: false,
        })
    }
    pub fn session(&self) -> u64 {
        self.session
    }
    /// Whether the next revision is a change against an acknowledged one.
    pub fn based(&self) -> bool {
        self.acknowledged != 0 && self.flight.is_none()
    }

    /// The snapshot of the latest revision, including one in flight, as input acceptance
    /// reads it: its node records, their tree and the navigation entries.
    pub fn snapshot(&self) -> Ref<'_, Snapshot> {
        {
            let mut shown = self.shown.borrow_mut();
            let (snapshot, behind) = &mut *shown;
            for r in behind.drain(..) {
                snapshot
                    .apply(&r)
                    .expect("a published revision applies to the shown snapshot");
            }
        }
        Ref::map(self.shown.borrow(), |s| &s.0)
    }

    /// A revision of `tables` against `held`, the tables of the acknowledged revision; whole
    /// when none is acknowledged. `None` when nothing changed.
    pub fn make(
        &mut self,
        held: Option<&Tables>,
        tables: &Tables,
    ) -> Result<Option<Revision>, String> {
        let held = held.filter(|_| self.based());
        let Some(held) = held else {
            let change = Change {
                items: tables.items.iter().collect(),
                rows: tables.sides.clone(),
                removals: Vec::new(),
            };
            return self.publish(&tables.roots, change, true).map(Some);
        };
        if held == tables {
            return Ok(None);
        }
        let change = compare(held, tables);
        self.publish(&tables.roots, change, false).map(Some)
    }

    /// The revision the comparison of `tables` with `held` builds under `header`, without
    /// publishing it: what a revision built another way must equal byte for byte.
    #[cfg(test)]
    pub fn compared(
        header: Header,
        held: &Tables,
        tables: &Tables,
    ) -> Result<Option<Revision>, String> {
        if held == tables {
            return Ok(None);
        }
        encode(header, &tables.roots, compare(held, tables)).map(Some)
    }

    /// A change against the acknowledged revision; `None` when it carries nothing.
    pub fn change(
        &mut self,
        roots: &[u32],
        change: Change<'_>,
    ) -> Result<Option<Revision>, String> {
        if !self.based() {
            return Err("a change needs an acknowledged base; publish whole".into());
        }
        let mut rows = 0;
        each_side(&mut Count(&change.rows, &mut rows));
        if change.items.is_empty() && rows == 0 && change.removals.is_empty() {
            return Ok(None);
        }
        #[cfg(test)]
        if std::mem::take(&mut self.refuse) {
            return Err("seeded: the change is refused".into());
        }
        self.publish(roots, change, false).map(Some)
    }

    fn publish(
        &mut self,
        roots: &[u32],
        change: Change<'_>,
        whole: bool,
    ) -> Result<Revision, String> {
        let revision = (self.revision.checked_add(1))
            .ok_or("revision sequence exhausted; restart the session")?;
        let base = if whole { 0 } else { self.acknowledged };
        let header = Header {
            session: self.session,
            revision,
            base,
            schema: exact_scene::SCHEMA,
            generation: self.generation,
            whole: u32::from(whole),
            ..Header::default()
        };
        let r = encode(header, roots, change)?;
        {
            let mut shown = self.shown.borrow_mut();
            let (snapshot, behind) = &mut *shown;
            let part = shown_part(&r);
            if whole || behind.len() >= BEHIND {
                for b in behind.drain(..) {
                    snapshot.apply(&b)?;
                }
                snapshot.apply(&part)?;
            } else {
                behind.push(part);
            }
        }
        self.revision = revision;
        self.flight = Some(revision);
        Ok(r)
    }

    /// The host presented `ack.revision`, the one in flight.
    pub fn acknowledge(&mut self, ack: &exact_scene::Acknowledgement) -> Result<(), String> {
        if (ack.session, ack.generation) != (self.session, self.generation) {
            return Err("an acknowledgement from another session; restart that consumer".into());
        }
        let n = ack.revision;
        if n == self.acknowledged && n != 0 {
            return Ok(());
        }
        if self.flight != Some(n) {
            return Err(format!(
                "revision {n} was not published since the acknowledged one; acknowledge the revision presented"
            ));
        }
        self.acknowledged = n;
        self.flight = None;
        Ok(())
    }

    /// The host refused a revision: the next is whole.
    pub fn refused(&mut self) {
        self.acknowledged = 0;
        self.flight = None;
    }
}

/// The part of a revision the shown snapshot applies: the node records, the tree and the
/// navigation entries, which are all that input acceptance reads (a node's generation and
/// flags, its ancestors and the entries that cover it). Every other side table is left
/// out, so applying a change copies the entries and not the scene's side rows.
fn shown_part(r: &Revision) -> Revision {
    let (node, entry) = (
        Table::Node as u32,
        <exact_scene::Entry as Side>::TABLE as u32,
    );
    let kept = |t: u32| t == node || t == entry;
    let mut part = Revision {
        header: r.header,
        nodes: r.nodes.clone(),
        children: r.children.clone(),
        entries: r.entries.clone(),
        removals: r
            .removals
            .iter()
            .filter(|x| kept(x.table))
            .cloned()
            .collect(),
        ..Revision::default()
    };
    if !part.entries.is_empty() {
        part.utf8.clone_from(&r.utf8);
    }
    part.header.tables &= 1 << node | 1 << entry;
    part
}

/// What `tables` changes against `held`: the items that differ, in preorder; the side rows
/// that differ; and the removals, nodes first, then by table and key.
fn compare<'a>(held: &Tables, tables: &'a Tables) -> Change<'a> {
    let (old, new) = (placed(held), placed(tables));
    let gone = |i: &&Item| {
        new.get(&i.node.node)
            .is_none_or(|n| n.0.node.generation != i.node.generation)
    };
    let gone: Vec<&Item> = held.items.iter().filter(gone).collect();
    let wiped: std::collections::BTreeSet<u32> = gone.iter().map(|i| i.node.node).collect();
    let mut removals: Vec<Removal> = gone
        .iter()
        .map(|i| Removal::new(i.node.key(), Table::Node as u32))
        .collect();
    let items = tables
        .items
        .iter()
        .filter(|i| old.get(&i.node.node) != new.get(&i.node.node))
        .collect();
    let mut diff = Diff {
        old: &held.sides,
        new: &tables.sides,
        wiped: &wiped,
        rows: Sides::default(),
        removals: Vec::new(),
    };
    each_side(&mut diff);
    removals.append(&mut diff.removals);
    Change {
        items,
        rows: diff.rows,
        removals,
    }
}

/// Each node's record and parent, by id.
fn placed(t: &Tables) -> std::collections::BTreeMap<u32, (&Item, Option<u32>)> {
    let parents = t
        .items
        .iter()
        .flat_map(|i| i.children.iter().map(|&c| (c, i.node.node)));
    let parents: std::collections::BTreeMap<u32, u32> = parents.collect();
    t.items
        .iter()
        .map(|i| (i.node.node, (i, parents.get(&i.node.node).copied())))
        .collect()
}

struct Diff<'a> {
    old: &'a Sides,
    new: &'a Sides,
    wiped: &'a std::collections::BTreeSet<u32>,
    rows: Sides,
    removals: Vec<Removal>,
}
impl Visit for Diff<'_> {
    fn side<R: Side>(&mut self) {
        let (old, new) = (R::of(self.old), R::of(self.new));
        let wiped = |k: &u64| R::BY_NODE && self.wiped.contains(&(*k as u32));
        for (k, row) in new
            .iter()
            .filter(|(k, row)| wiped(k) || old.get(k) != Some(row))
        {
            R::of_mut(&mut self.rows).insert(*k, row.clone());
        }
        let gone = old.keys().filter(|k| !new.contains_key(k) && !wiped(k));
        let table = R::TABLE as u32;
        self.removals
            .extend(gone.map(|&key| Removal::new(key, table)));
    }
}

struct Count<'a>(&'a Sides, &'a mut usize);
impl Visit for Count<'_> {
    fn side<R: Side>(&mut self) {
        *self.1 += R::of(self.0).len();
    }
}

/// Pack the roots, the items, the side rows and the removals into one revision.
fn encode(header: Header, roots: &[u32], change: Change<'_>) -> Result<Revision, String> {
    let len = |n: usize| -> Result<u32, String> {
        u32::try_from(n).map_err(|_| "a revision table exceeds u32; split the screen".into())
    };
    let mut r = Revision {
        header,
        ..Revision::default()
    };
    r.header.roots = len(roots.len())?;
    r.children = roots.to_vec();
    for item in change.items {
        let mut n = item.node;
        n.children_offset = len(r.children.len())?;
        n.children_count = len(item.children.len())?;
        r.children.extend(&item.children);
        r.nodes.push(n);
        r.header.tables |= 1 << Table::Node as u32;
    }
    struct Feed<'a>(&'a mut Revision, &'a Sides, Result<(), String>);
    impl Visit for Feed<'_> {
        fn side<R: Side>(&mut self) {
            for (row, text) in R::of(self.1).values() {
                let r = &mut *self.0;
                let (Ok(at), Ok(count)) = (u32::try_from(r.utf8.len()), u32::try_from(text.len()))
                else {
                    self.2 = Err("a revision's text exceeds u32; split the screen".into());
                    return;
                };
                let mut row = *row;
                row.set_text((at, count));
                r.utf8.extend_from_slice(text.as_bytes());
                R::rows_mut(r).push(row);
                r.header.tables |= 1 << R::TABLE as u32;
            }
        }
    }
    let mut feed = Feed(&mut r, &change.rows, Ok(()));
    each_side(&mut feed);
    feed.2?;
    r.header.tables |= change.removals.iter().fold(0, |m, x| m | 1 << x.table);
    r.removals = change.removals;
    Ok(r)
}
