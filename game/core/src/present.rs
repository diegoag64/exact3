//! `present` (LLP 1183.000 F1): looks derived from saved state, in scopes that rerun
//! when what they read changed.

use crate::data::{Data, Writer};
use crate::hier::union;
use crate::looks::{Delta, LookValue, Looks, Owner, RowKey};
use crate::read::Read;
use crate::registry::{Look, Resource};
use crate::resources::Res;
use exact_game_data::{OrderedMap, OrderedSet};
use exact_game_store::{Class, Count, Entity, Fault, Revision, Stored, Work};
use std::panic::Location;

/// The person's settings, the same in every view. A change reruns every scope.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub reduced_motion: bool,
    pub increased_contrast: bool,
    pub dark: bool,
}

/// What one present did: look rows by what happened to them, and scopes run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PresentReport {
    pub added: u64,
    pub changed: u64,
    pub removed: u64,
    /// Rows a rerun scope declared again with an equal value.
    pub kept: u64,
    /// Scopes that ran because something they read changed.
    pub scopes_rerun: u64,
    /// Scopes that run every time: `each_always` and `global`.
    pub scopes_always: u64,
}

/// A proof run found a row the incremental present left stale: a scope read
/// something it did not declare.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PresentMismatch {
    pub owner: Owner,
    /// The look's name, or its id when no registered list declares it.
    pub look: String,
}

impl std::fmt::Display for PresentMismatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "the look `{}` of {:?} differs when every scope runs: its scope reads something \
             it does not declare; read a resource through `out.resource`, or use `each_always`",
            self.look, self.owner
        )
    }
}

/// The key of a look instance: any `Data + Eq` value, or a `str`.
pub trait Key {
    #[doc(hidden)]
    fn write(&self, w: &mut Writer);
}

impl<T: Data + Eq> Key for T {
    fn write(&self, w: &mut Writer) {
        self.encode(w);
    }
}

impl Key for str {
    fn write(&self, w: &mut Writer) {
        w.str(self);
    }
}

/// A behaviour of `present` broken on purpose, for its check to refuse
/// (LLP 1177.010 W1). It can be injected in a development build only.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresentFault {
    /// Every marked row is gathered before any scope asks.
    GatherUnscoped,
    /// The columns' marked rows are gathered by one sort, not merged.
    GatherBySort,
    /// Marks outside current and previous scope membership are admitted.
    GatherUnrelated,
    /// Each column copies the accumulated union.
    PairwiseUnion,
    /// The merge copies tails without recording those copies.
    SkipTailCount,
    /// Temporary storage is discarded before each group gathers.
    AllocateScratch,
    /// Equal entity looks are boxed again before commit.
    AllocateDeclarations,
    /// Walking a changed resource's users allocates a traversal stack.
    AllocateResourceWalk,
    /// Scopes are stored densely up to the highest entity index.
    DenseScopes,
    /// Finding a changed resource's users scans every registered user.
    ScanResourceUsers,
    /// Present's sorts allocate fresh scratch on every call.
    AllocateSort,
}

/// Work `present` counts in a development build; zero in a release.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PresentWork {
    /// Entities gathered from the marks of the saved and derived columns.
    pub gathered: u64,
    /// Comparisons that put them in order.
    pub comparisons: u64,
    /// Input marks, membership entries and merge entries visited.
    pub visited: u64,
    /// Entries written to temporary lists, masks and the emitted union.
    pub copied: u64,
    /// Slots allocated for temporary candidate storage.
    pub allocated: u64,
    /// Membership entries and comparisons used to join current and prior members.
    pub membership: u64,
    /// Scope map comparisons or dense scope slots touched on commit.
    pub scope_slots: u64,
    /// Index comparisons and visited user entries resolving changed resources.
    pub user_steps: u64,
}

/// What one scope declared the last time it ran.
#[derive(Default)]
struct Scope {
    rows: Vec<RowKey>,
    /// The ids of the resources it read through `out.resource`.
    reads: Vec<u64>,
}

/// The scopes one `each`, `each_always` or `global` call makes.
struct Group {
    at: &'static Location<'static>,
    component: u64,
    scopes: OrderedMap<u32, Scope>,
    members: Vec<u32>,
    keys: Vec<RowKey>,
    reads: Vec<u64>,
    /// The one world scope, whose key is not an entity index.
    world: Option<Scope>,
    /// Each resource a scope read, with that scope.
    users: OrderedSet<(u64, u32)>,
}

/// The scopes of one look store, and what they have read up to.
pub(crate) struct Scopes {
    groups: Vec<Group>,
    since: Revision,
    settings: Option<Settings>,
    /// Set at the start, by a load and by a restore: the store is dropped and
    /// every scope runs.
    pub stale: bool,
    /// Set while a present runs. One that a panic unwound out of leaves it set,
    /// and the present after it starts the look store over.
    pub unfinished: bool,
    /// Reused by sorts a present performs every tick.
    sort: crate::data::SortScratch,
    scratch: Scratch,
    resources: Vec<u64>,
    #[cfg(debug_assertions)]
    pub faults: std::cell::Cell<u16>,
    #[cfg(debug_assertions)]
    pub work: std::cell::Cell<PresentWork>,
}

impl Default for Scopes {
    fn default() -> Scopes {
        Scopes {
            groups: Vec::new(),
            since: Revision(0),
            settings: None,
            stale: true,
            unfinished: false,
            sort: crate::data::SortScratch::new(),
            scratch: Scratch::default(),
            resources: Vec::new(),
            #[cfg(debug_assertions)]
            faults: Default::default(),
            #[cfg(debug_assertions)]
            work: Default::default(),
        }
    }
}

/// What a running scope has declared so far.
pub(crate) struct Run {
    scope: (u32, u32),
    pub rows: Vec<(RowKey, Box<dyn LookValue>)>,
    keys: Vec<RowKey>,
    reads: Vec<u64>,
}

impl Run {
    pub fn new(scope: (u32, u32)) -> Run {
        Run {
            scope,
            rows: Vec::new(),
            keys: Vec::new(),
            reads: Vec::new(),
        }
    }

    pub fn set<L: Look>(&mut self, owner: Owner, value: L) {
        let key = (owner, L::ID);
        if !self.keys.contains(&key) {
            self.keys.push(key.clone());
        }
        match self.rows.iter_mut().find(|(k, _)| *k == key) {
            Some(row) => row.1 = Box::new(value),
            None => self.rows.push((key, Box::new(value))),
        }
    }

    pub fn instance<K: Key + ?Sized>(&mut self, key: &K) -> Instance<'_> {
        let mut w = Writer::new();
        key.write(&mut w);
        Instance {
            owner: Owner::Instance {
                scope: self.scope,
                key: w.into_bytes().into(),
            },
            run: self,
        }
    }
}

/// A keyed look instance: something drawn that is not an entity.
pub struct Instance<'a> {
    run: &'a mut Run,
    owner: Owner,
}

impl Instance<'_> {
    /// Sets a look on the instance.
    pub fn look<L: Look>(self, value: L) -> Self {
        self.run.set(self.owner.clone(), value);
        self
    }
}

/// What the world's scope declares: instances, and the resources it depends on.
pub struct GlobalOut<'a> {
    run: &'a mut Run,
}

impl GlobalOut<'_> {
    /// A look instance under a key. Declaring it again replaces it; a scope that
    /// stops declaring it removes it.
    pub fn instance<K: Key + ?Sized>(&mut self, key: &K) -> Instance<'_> {
        self.run.instance(key)
    }

    /// Reads a resource and declares the scope's dependency on it: the scope
    /// reruns when the resource is written.
    #[track_caller]
    pub fn resource<'w, R: Resource>(&mut self, w: &Read<'w>) -> Res<'w, R> {
        if !self.run.reads.contains(&R::ID) {
            self.run.reads.push(R::ID);
        }
        w.resource()
    }
}

/// What one entity's scope declares: looks on the entity, and what [`GlobalOut`]
/// declares.
pub struct Out<'a> {
    global: GlobalOut<'a>,
    entity: Entity,
    looks: &'a Looks,
    log_kept: bool,
}

impl<'a> std::ops::Deref for Out<'a> {
    type Target = GlobalOut<'a>;
    fn deref(&self) -> &GlobalOut<'a> {
        &self.global
    }
}

impl std::ops::DerefMut for Out<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.global
    }
}

impl Out<'_> {
    /// Sets a look on the scope's entity.
    pub fn look<L: Look>(&mut self, value: L) -> &mut Self {
        let run = &mut self.global.run;
        let key = (Owner::Entity(self.entity), L::ID);
        if !self.log_kept && self.looks.get::<L>(self.entity) == Some(&value) {
            if !run.keys.contains(&key) {
                run.keys.push(key.clone());
            }
            run.rows.retain(|(k, _)| *k != key);
        } else {
            run.set(key.0, value);
        }
        self
    }
}

/// What `present` writes through.
pub struct Present<'a> {
    looks: &'a mut Looks,
    scopes: &'a mut Scopes,
    /// The ids of resources written since the last present, gathered once.
    resources_gathered: bool,
    /// Every scope runs: the first present after a load or a restore, or a change
    /// of settings.
    all: bool,
    work: Work,
    report: PresentReport,
}

impl Present<'_> {
    fn group(&mut self, at: &'static Location<'static>, component: u64) -> usize {
        let groups = &mut self.scopes.groups;
        let same = |g: &Group| g.at == at && g.component == component;
        groups.iter().position(same).unwrap_or_else(|| {
            let (scopes, users) = (OrderedMap::new(), OrderedSet::new());
            groups.push(Group {
                at,
                component,
                scopes,
                members: Vec::new(),
                keys: Vec::new(),
                reads: Vec::new(),
                world: None,
                users,
            });
            groups.len() - 1
        })
    }

    /// Replaces what a scope declared with what it declares now.
    fn commit(&mut self, group: usize, key: u32, run: Option<Run>) {
        #[cfg(debug_assertions)]
        let dense = self.scopes.fault(PresentFault::DenseScopes);
        let g = &mut self.scopes.groups[group];
        #[cfg(debug_assertions)]
        let before_scopes = g.scopes.comparisons();
        let old = match key {
            u32::MAX => g.world.take(),
            _ => g.scopes.remove(&key),
        };
        if old.is_none() && run.is_none() {
            return;
        }
        let mut old = old.unwrap_or_default();
        old.reads.iter().for_each(|read| {
            g.users.remove(&(*read, key));
        });
        let mut delta = Delta::default();
        let (rows, keys, reads) = run.map_or((Vec::new(), Vec::new(), None), |run| {
            (run.rows, run.keys, Some(run.reads))
        });
        self.work.add(Count::LookRowsWritten, keys.len() as u64);
        let log_kept = self.work.fault(Fault::LogKeptLooks);
        delta.kept = (keys.len() - rows.len()) as u64;
        // Equal declarations stay in the store; only replacements and departures
        // pass through apply. The declared key order still owns later removals.
        old.rows.retain(|key| !keys.contains(key));
        self.looks.apply(&old.rows, rows, &mut delta, log_kept);
        old.rows.clear();
        old.reads.clear();
        g.keys = old.rows;
        g.reads = old.reads;
        #[cfg(debug_assertions)]
        if self.work.fault(Fault::LookSkipsUntil) {
            self.looks.forget_tracks();
        }
        if let Some(reads) = reads {
            for read in &reads {
                g.users.insert((*read, key));
            }
            let scope = Scope { rows: keys, reads };
            if key == u32::MAX {
                g.world = Some(scope);
            } else {
                g.scopes.insert(key, scope);
            }
        }
        #[cfg(debug_assertions)]
        if key != u32::MAX {
            let steps = if dense {
                let mut dense_scopes = Vec::new();
                dense_scopes.resize(key as usize + 1, false);
                dense_scopes[key as usize] = true;
                std::hint::black_box(&dense_scopes);
                dense_scopes.len() as u64
            } else {
                g.scopes.comparisons() - before_scopes + 1
            };
            self.scopes.count(|c| c.scope_slots += steps);
        }
        self.report.added += delta.added;
        self.report.changed += delta.changed;
        self.report.removed += delta.removed;
        self.report.kept += delta.kept;
    }

    /// Reads every column's marks but retains only this group's members.
    fn gather(&self, w: &Read, scratch: &mut Scratch) {
        let columns = w
            .world
            .store
            .columns()
            .iter()
            .enumerate()
            .filter(|(slot, _)| {
                !(self.work.fault(Fault::PresentSkipsDerived)
                    && w.world.schema.columns[*slot].class == Class::Derived)
            })
            .map(|(_, column)| column.marked(self.scopes.since.0).map(|(index, _)| index));
        gather_marks(columns, scratch, self.scopes)
    }

    /// The scopes of a group to run: every entity with `C` and every scope there
    /// is, or only those something changed for.
    fn targets<C: Stored>(&mut self, w: &Read, group: usize, every: bool) -> Vec<u32> {
        let mut s = std::mem::take(&mut self.scopes.scratch);
        if self.scopes.fault(PresentFault::AllocateScratch) {
            s = Scratch::default();
        }
        let before = s.capacity();
        s.current.clear();
        s.previous.clear();
        s.users.clear();
        s.targets.clear();
        s.current
            .extend(w.query::<&C>().iter().map(|(e, _)| e.index));
        s.previous
            .extend_from_slice(&self.scopes.groups[group].members);
        if every {
            s.targets.extend_from_slice(&s.current);
            s.targets.extend_from_slice(&s.previous);
            #[cfg(debug_assertions)]
            self.scopes
                .sort
                .set_fault(if self.scopes.fault(PresentFault::AllocateSort) {
                    crate::data::SortFault::Allocate
                } else {
                    crate::data::SortFault::None
                });
            crate::data::shared_sort_by_with(&mut s.targets, &mut self.scopes.sort, Ord::cmp);
            s.targets.dedup();
        } else {
            let compared = union(&s.current, &s.previous, &mut s.members);
            self.scopes.count(|c| {
                c.membership += (s.current.len() + s.previous.len()) as u64 + compared;
                c.copied += (s.current.len() + s.previous.len() + s.members.len()) as u64;
            });
            self.gather(w, &mut s);
            if !self.resources_gathered {
                self.scopes.resources.clear();
                self.scopes.resources.extend(
                    w.world
                        .schema
                        .resources
                        .iter()
                        .enumerate()
                        .filter(|(slot, _)| w.world.resources.marked(*slot, self.scopes.since))
                        .map(|(_, r)| r.id),
                );
                self.resources_gathered = true;
            }
            #[cfg(debug_assertions)]
            {
                let walk = if self.scopes.fault(PresentFault::AllocateResourceWalk) {
                    exact_game_data::IndexFault::AllocatingWalk
                } else {
                    exact_game_data::IndexFault::None
                };
                self.scopes.groups[group].users.set_fault(walk);
            }
            let scan_users = self.scopes.fault(PresentFault::ScanResourceUsers);
            let g = &self.scopes.groups[group];
            for id in &self.scopes.resources {
                if scan_users {
                    for (resource, key) in g.users.iter() {
                        self.scopes.count(|c| c.user_steps += 1);
                        if resource == id {
                            s.users.push(*key);
                        }
                    }
                } else {
                    #[cfg(debug_assertions)]
                    let before_cmp = g.users.comparisons();
                    let before_len = s.users.len();
                    s.users.extend(
                        g.users
                            .range_from(&(*id, 0))
                            .take_while(move |(resource, _)| resource == id)
                            .map(|(_, key)| *key),
                    );
                    #[cfg(debug_assertions)]
                    {
                        let steps = (g.users.comparisons() - before_cmp)
                            + (s.users.len() - before_len) as u64;
                        self.scopes.count(|c| c.user_steps += steps);
                    }
                    let _ = before_len;
                }
            }
            #[cfg(debug_assertions)]
            self.scopes
                .sort
                .set_fault(if self.scopes.fault(PresentFault::AllocateSort) {
                    crate::data::SortFault::Allocate
                } else {
                    crate::data::SortFault::None
                });
            crate::data::shared_sort_by_with(&mut s.users, &mut self.scopes.sort, Ord::cmp);
            s.users.dedup();
            let compared = union(&s.dirty, &s.users, &mut s.targets);
            self.scopes.count(|c| {
                c.comparisons += compared;
                c.visited += (s.dirty.len() + s.users.len()) as u64;
                c.copied += s.targets.len() as u64;
            });
        }
        self.scopes
            .count(|c| c.allocated += s.capacity().saturating_sub(before) as u64);
        std::mem::swap(&mut s.current, &mut self.scopes.groups[group].members);
        let targets = std::mem::take(&mut s.targets);
        self.scopes.scratch = s;
        targets
    }

    fn run<C: Stored>(
        &mut self,
        w: &Read,
        at: &'static Location<'static>,
        always: bool,
        mut scope: impl FnMut(Entity, &C, &mut Out<'_>),
    ) {
        let group = self.group(at, C::ID);
        let targets = self.targets::<C>(w, group, always || self.all);
        for &index in &targets {
            let found = w.world.store.at(index).filter(|e| w.has::<C>(*e));
            let run = found.map(|entity| {
                let mut run = Run::new((group as u32, index));
                run.keys = std::mem::take(&mut self.scopes.groups[group].keys);
                run.reads = std::mem::take(&mut self.scopes.groups[group].reads);
                let value = w.require::<C>(entity);
                scope(
                    entity,
                    &value,
                    &mut Out {
                        global: GlobalOut { run: &mut run },
                        entity,
                        looks: self.looks,
                        log_kept: self.work.fault(Fault::LogKeptLooks)
                            || self.scopes.fault(PresentFault::AllocateDeclarations),
                    },
                );
                let count = if always {
                    Count::ScopesAlways
                } else {
                    Count::ScopesRerun
                };
                self.work.add(count, 1);
                match always {
                    true => self.report.scopes_always += 1,
                    false => self.report.scopes_rerun += 1,
                }
                run
            });
            self.commit(group, index, run);
        }
        self.scopes.scratch.targets = targets;
    }

    /// Runs `scope` once for each entity with `C`, as that entity's scope.
    ///
    /// A scope reruns when a saved or a derived component of its entity was marked
    /// since the last present (a world pose among them, and what a capability
    /// publishes), when a resource it read through `out.resource` was written,
    /// when the settings changed, and on the first present after a load or a
    /// restore. When it reruns, what it declares replaces what it declared before.
    /// A scope that does not rerun keeps its looks, and a scope whose entity is
    /// gone is removed with them.
    #[track_caller]
    pub fn each<C: Stored>(&mut self, w: &Read, scope: impl FnMut(Entity, &C, &mut Out<'_>)) {
        self.run(w, Location::caller(), false, scope);
    }

    /// As [`Present::each`], with scopes that rerun at every present.
    #[track_caller]
    pub fn each_always<C: Stored>(
        &mut self,
        w: &Read,
        scope: impl FnMut(Entity, &C, &mut Out<'_>),
    ) {
        self.run(w, Location::caller(), true, scope);
    }

    /// Runs `scope` as the world's scope. It reruns at every present.
    #[track_caller]
    pub fn global(&mut self, scope: impl FnOnce(&mut GlobalOut<'_>)) {
        let group = self.group(Location::caller(), 0);
        let mut run = Run::new((group as u32, u32::MAX));
        scope(&mut GlobalOut { run: &mut run });
        self.work.add(Count::ScopesAlways, 1);
        self.report.scopes_always += 1;
        self.commit(group, u32::MAX, Some(run));
    }
}

/// Runs a game's `present` over a look store and its scopes.
pub(crate) fn present(
    read: Read,
    looks: &mut Looks,
    scopes: &mut Scopes,
    settings: &Settings,
    call: fn(&Read, &mut Present, &Settings),
) -> PresentReport {
    let w = read.world;
    let work = w.store.work().clone();
    if scopes.stale {
        // The look store is empty: it is new, or a restore emptied it.
        scopes.groups.clear();
    }
    let all =
        scopes.stale || scopes.settings != Some(*settings) || work.fault(Fault::RerunEveryScope);
    let mut p = Present {
        looks,
        scopes,
        resources_gathered: false,
        all,
        work,
        report: PresentReport::default(),
    };
    if !all && p.scopes.fault(PresentFault::GatherUnscoped) {
        p.gather(&read, &mut Scratch::default());
    }
    // The handle cannot write; the store refuses a write here all the same.
    let read_only = w.store.read_only();
    call(&read, &mut p, settings);
    drop(read_only);
    let report = p.report;
    scopes.since = w.store.revision();
    scopes.settings = Some(*settings);
    scopes.stale = false;
    report
}

impl Scopes {
    fn fault(&self, _fault: PresentFault) -> bool {
        #[cfg(debug_assertions)]
        return self.faults.get() & (1 << _fault as u16) != 0;
        #[cfg(not(debug_assertions))]
        false
    }

    fn count(&self, _add: impl FnOnce(&mut PresentWork)) {
        #[cfg(debug_assertions)]
        {
            let mut work = self.work.get();
            _add(&mut work);
            self.work.set(work);
        }
    }

    pub fn work(&self) -> PresentWork {
        #[cfg(debug_assertions)]
        return self.work.get();
        #[cfg(not(debug_assertions))]
        PresentWork::default()
    }

    pub fn reset(&self) {
        #[cfg(debug_assertions)]
        self.work.set(PresentWork::default());
    }

    #[cfg(debug_assertions)]
    pub fn inject(&self, fault: PresentFault) {
        self.faults.set(self.faults.get() | (1 << fault as u16));
    }
}

#[cfg(debug_assertions)]
impl Scopes {
    /// The revision the last present read up to: zero when the next present runs
    /// every scope.
    pub(crate) fn since(&self) -> Revision {
        match self.stale {
            true => Revision(0),
            false => self.since,
        }
    }
}

/// Capacity follows the largest member lists and resource-user lists held, not
/// the highest entity index. Each vector grows geometrically; words hold at most
/// one entry per 64-index page containing a member.
#[derive(Default)]
struct Scratch {
    current: Vec<u32>,
    previous: Vec<u32>,
    members: Vec<u32>,
    dirty: Vec<u32>,
    users: Vec<u32>,
    targets: Vec<u32>,
    words: std::collections::HashMap<
        u32,
        u64,
        std::hash::BuildHasherDefault<std::collections::hash_map::DefaultHasher>,
    >,
}
impl Scratch {
    fn capacity(&self) -> usize {
        self.current.capacity()
            + self.previous.capacity()
            + self.members.capacity()
            + self.dirty.capacity()
            + self.users.capacity()
            + self.targets.capacity()
            + self.words.capacity()
    }
}

/// Sparse page words use a fixed hasher for lookup only. Output follows the
/// sorted membership list; hash-table iteration never determines entity order.
fn gather_marks(
    columns: impl Iterator<Item = impl Iterator<Item = u32>>,
    scratch: &mut Scratch,
    scopes: &Scopes,
) {
    #[cfg(debug_assertions)]
    if scopes.faults.get() & ((1 << PresentFault::AllocateScratch as u16) - 1) != 0 {
        scratch.dirty = gather_fault::gather_marks(columns, &scratch.members, scopes);
        return;
    }
    let Scratch {
        members,
        words,
        dirty,
        ..
    } = scratch;
    let pages = members
        .windows(2)
        .filter(|p| p[0] / 64 != p[1] / 64)
        .count()
        + usize::from(!members.is_empty());
    words.clear();
    words.reserve(pages);
    for &index in members.iter() {
        words.insert(index / 64, 0);
    }
    scopes.count(|w| {
        w.visited += 2 * members.len() as u64;
        w.copied += members.len() as u64;
    });
    for column in columns {
        scopes.count(|w| w.visited += 1);
        for index in column {
            scopes.count(|w| w.visited += 1);
            if let Some(word) = words.get_mut(&(index / 64)) {
                *word |= 1 << (index % 64);
                scopes.count(|w| w.copied += 1);
            }
        }
    }
    dirty.clear();
    dirty.reserve(members.len());
    for &index in members.iter() {
        scopes.count(|w| w.visited += 1);
        if words[&(index / 64)] >> (index % 64) & 1 != 0 {
            dirty.push(index);
            scopes.count(|w| w.copied += 1);
        }
    }
    scopes.count(|w| {
        w.gathered += dirty.len() as u64;
    });
}

#[cfg(debug_assertions)]
#[path = "tests/gather_fault.rs"]
mod gather_fault;

#[cfg(test)]
#[path = "tests/gather_merge.rs"]
mod gather_merge;
