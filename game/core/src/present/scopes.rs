//! Scope turns and declaration lookup (LLP 1183.000 F1).
use super::*;

/// What one scope declared the last time it ran.
#[derive(Clone, Default)]
pub(super) struct Scope {
    pub(super) stage: usize,
    pub(super) epoch: u64,
    pub(super) rows: Vec<RowKey>,
    pub(super) reads: Dependencies,
}

pub(super) type ScopeTable = exact_game_store::Sparse<Scope>;

/// The scopes one `each`, `each_always` or `global` call makes.
#[derive(Clone)]
pub(super) struct Group {
    pub(super) at: &'static Location<'static>,
    pub(super) component: u64,
    pub(super) scopes: ScopeTable,
    pub(super) world: Option<Scope>,
    /// Each dependency outside an own-column mask, with its reader.
    pub(super) users: PreparedMap<(Dep, u32), ()>,
    pub(super) columns: Vec<[u32; 3]>,
    pub(super) kinds: Vec<u32>,
    pub(super) initialized: bool,
}

impl Group {
    pub(super) fn scope(&self, key: u32) -> Option<&Scope> {
        if key == u32::MAX {
            self.world.as_ref()
        } else {
            self.scopes.get(key)
        }
    }
    pub(super) fn scope_mut(&mut self, key: u32) -> &mut Scope {
        (if key == u32::MAX {
            &mut self.world
        } else {
            self.scopes.entry(key)
        })
        .get_or_insert_with(Scope::default)
    }
}

impl Present<'_> {
    pub(super) fn group(&mut self, at: &'static Location<'static>, component: u64) -> usize {
        let turn = self.turn;
        self.turn += 1;
        #[cfg(all(test, debug_assertions))]
        if self.scopes.sequence_seed == 1 {
            for i in 0..turn {
                let _ = self.scopes.group_at(i);
            }
        }
        if let Some(g) = self.scopes.group_at(turn) {
            if g.component != component || cfg!(debug_assertions) && g.at != at {
                self.sequence_mismatch(at);
            }
        } else {
            if self.fixed {
                self.sequence_mismatch(at);
            }
            self.scopes.groups.push(Group {
                at,
                component,
                scopes: ScopeTable::default(),
                world: None,
                users: PreparedMap::default(),
                columns: vec![[0; 3]; self.read.world.schema.columns.len()],
                kinds: vec![0; 9 + self.read.world.schema.resources.len()],
                initialized: false,
            });
        }
        turn
    }
    pub(super) fn sequence_mismatch(&self, at: &'static Location<'static>) {
        #[cfg(all(test, debug_assertions))]
        if self.scopes.sequence_seed == 2 {
            return;
        }
        sequence(at.file(), at.line(), at.column());
    }

    #[cfg(not(debug_assertions))]
    pub(super) fn judge_publish_retained(&mut self) {
        let keep = self.read.world.schema.tracks.first();
        let mut any_reads_changed = false;
        let mut changed_rows: Vec<(usize, usize)> = Vec::new();
        for &i in &self.scopes.active {
            let run = &mut self.scopes.staging[i];
            for (r, (key, _, resolved)) in run.rows[..run.used].iter_mut().enumerate() {
                if self.looks.prepare_and_record_retained(key, resolved) {
                    self.report.changed += 1;
                    if keep.is_some() {
                        changed_rows.push((i, r));
                    }
                } else {
                    self.report.kept += 1;
                }
            }
            let g = &mut self.scopes.groups[run.scope.0 as usize];
            let old = if run.scope.1 == u32::MAX {
                g.world.as_ref()
            } else {
                g.scopes.get(run.scope.1)
            }
            .unwrap();
            run.reads_changed = old.reads != run.reads;
            if run.reads_changed {
                any_reads_changed = true;
                let mut before = old.reads.other.as_slice();
                let mut after = run.reads.other.as_slice();
                let prefix = before.iter().zip(after).take_while(|(a, b)| a == b).count();
                before = &before[prefix..];
                after = &after[prefix..];
                let suffix = before
                    .iter()
                    .rev()
                    .zip(after.iter().rev())
                    .take_while(|(a, b)| a == b)
                    .count();
                before = &before[..before.len() - suffix];
                after = &after[..after.len() - suffix];
                for dep in before {
                    if !after.contains(dep) {
                        g.users.remove(self.scopes.epoch, &(*dep, run.scope.1));
                    }
                }
                for dep in after {
                    if !before.contains(dep) {
                        g.users
                            .stage_insert(self.scopes.epoch, (*dep, run.scope.1), ());
                    }
                }
            }
            if run.key_peak > 4 * run.key_used.max(1) {
                run.writer = Writer::default();
                run.key_peak = 0;
            }
            let (own, other) = (run.reads.own.len(), run.reads.other.len());
            run.reads.contract(own, other);
        }
        if let Some(keep) = keep {
            (keep.stage)(
                self.scopes,
                self.looks,
                &changed_rows,
                &self.read.world.schema.registration,
            );
        }
        if any_reads_changed {
            let mut arrival_sort = Default::default();
            for g in &mut self.scopes.groups {
                g.users
                    .finish_inserts(self.scopes.epoch, Some(&mut arrival_sort));
                g.users.contract(self.scopes.epoch, false);
            }
        }
        self.looks.reserve_publish();
        if !self.scopes.groups.is_empty()
            || !self
                .read
                .recorder
                .unwrap()
                .outside
                .borrow()
                .other
                .is_empty()
        {
            self.read.world.store.close_marks();
        }
        self.looks.begin(
            self.proof_breaks
                .take()
                .unwrap_or_else(|| self.read.world.breaks.take()),
        );
        for &i in &self.scopes.active {
            let run = &mut self.scopes.staging[i];
            let scope = Some(run.scope);
            for (_, value, resolved) in &mut run.rows[..run.used] {
                if resolved.changed {
                    self.looks.publish(value, resolved, scope);
                }
            }
            run.published = true;
            if run.reads_changed {
                let g = &mut self.scopes.groups[run.scope.0 as usize];
                let old = if run.scope.1 == u32::MAX {
                    g.world.as_mut()
                } else {
                    g.scopes.entry(run.scope.1).as_mut()
                }
                .unwrap();
                change_reads(&mut g.columns, &mut g.kinds, &old.reads, false);
                change_reads(&mut g.columns, &mut g.kinds, &run.reads, true);
                std::mem::swap(&mut old.reads, &mut run.reads);
            }
            run.reads.clear();
        }
        self.looks.publish_tail();
        if let Some(keep) = keep {
            (keep.publish)(self.scopes, self.looks);
        }
        if any_reads_changed {
            self.settle();
        } else {
            let _ = self.looks.settle(true);
        }
    }
}

impl Scopes {
    #[inline(always)]
    fn group_at(&self, turn: usize) -> Option<&Group> {
        self.groups.get(turn).inspect(|_| {
            #[cfg(debug_assertions)]
            self.group_steps.set(self.group_steps.get() + 1);
        })
    }
}

#[derive(Default)]
pub(super) struct Declarations(pub(super) Option<Box<crate::data::OrderedMap<RowKey, usize>>>);
impl Clone for Declarations {
    fn clone(&self) -> Self {
        let mut copy = Self::default();
        if let Some(index) = &self.0 {
            let values = copy.0.get_or_insert_with(Default::default);
            for (key, at) in index.iter() {
                values.insert(key.clone(), *at);
            }
        }
        copy
    }
}
impl Run {
    pub(super) fn declare_instance(
        &mut self,
        scope: (u32, u32),
        look_id: u64,
        empty: fn() -> Erased,
    ) -> usize {
        #[cfg(not(all(test, debug_assertions)))]
        if self.same && self.used < self.declared {
            if let (Owner::Instance { scope: s, key }, id) = &self.rows[self.used].0 {
                if *s == scope && *id == look_id && &**key == self.writer.as_bytes() {
                    let at = self.used;
                    self.used += 1;
                    return at;
                }
            }
        }
        let owner = Owner::Instance {
            scope,
            key: self.writer.as_bytes().into(),
        };
        self.declare((owner, look_id), empty)
    }

    pub(super) fn declare(&mut self, key: RowKey, empty: fn() -> Erased) -> usize {
        // Fast path: a retained scope declaring its previous keys in order.
        // `self.same` starts from `run.published` in `prepare`, so previously
        // published rows in `0..self.declared` are distinct.
        #[cfg(not(all(test, debug_assertions)))]
        if self.same && self.used < self.declared && self.rows[self.used].0 == key {
            let at = self.used;
            self.used += 1;
            return at;
        }
        let threshold = 84;
        #[cfg(all(test, debug_assertions))]
        let threshold = match self.declaration_seed {
            1 => usize::MAX,
            2 => 1,
            _ => threshold,
        };
        let at = if self.used < threshold {
            self.rows[..self.used]
                .iter()
                .rposition(|(k, _, _)| {
                    #[cfg(debug_assertions)]
                    {
                        self.declaration_steps += 1;
                    }
                    k == &key
                })
                .unwrap_or(self.used)
        } else {
            let index = self.index.0.get_or_insert_with(Default::default);
            #[cfg(debug_assertions)]
            let before = index.comparisons();
            if index.is_empty() {
                #[cfg(debug_assertions)]
                {
                    self.index_builds += 1;
                }
                for (i, row) in self.rows[..self.used].iter().enumerate() {
                    index.insert(row.0.clone(), i);
                }
            }
            let at = index.get(&key).copied().unwrap_or(self.used);
            if at == self.used {
                index.insert(key.clone(), at);
            }
            #[cfg(debug_assertions)]
            {
                self.declaration_steps += index.comparisons() - before;
            }
            at
        };
        self.used += usize::from(at == self.used);
        if let Some(row) = self.rows.get_mut(at) {
            if row.0 != key {
                row.0 = key;
                row.2.born = 0;
                self.same = false;
            }
        } else {
            self.rows.push((key, empty(), Default::default()));
            self.same = false;
        }
        at
    }
}
#[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
macro_rules! refusals {
    ($( $name:ident($($arg:ident: $ty:ty),*) = $code:literal: $message:literal; )*) => {
        $(
        #[cold]
        pub(crate) fn $name($($arg: $ty),*) -> crate::data::refusal::Fragment {
            crate::data::refusal::Fragment::new(format!($message), $code, vec![$($arg.into()),*])
        })*
    };
}
#[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
refusals! {
    look_type(first: &'static str, second: &'static str) = "E0754": "look types `{first}` and `{second}` have the same identity; give one #[data(name = \"unique_name\")]";
    description(found: u64, expected: u64) = "E0752": "the look part names description {found:#018x}, and this build reads {expected:#018x}; bake the look rows with this build's description";
    look_part(row: u64, key: u64) = "E0753": "look row {row:#018x} at key {key:#018x} is unlisted, out of order or not canonical; bake the look rows with this build's description";
}
macro_rules! scope_refusal {
    ($name:ident($($arg:ident: $ty:ty),*) = $code:literal: $message:literal;) => {
        #[cold]
        pub(crate) fn $name($($arg: $ty),*) -> ! {
            #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
            panic!($message);
            #[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
            crate::data::refusal::raise_refusal(crate::data::refusal::Refusal {
                code: $code, arguments: vec![$($arg.into()),*],
            });
        }
    };
}
macro_rules! look_refusal {
    ($name:ident($($arg:ident: $ty:ty),*) = $code:literal: $message:literal;) => {
        #[cold]
        pub(crate) fn $name($($arg: $ty),*) -> ! {
            #[cfg(not(target_arch = "wasm32"))]
            std::panic::panic_any(crate::data::refusal::Fragment::new(format!($message), $code, vec![$($arg.into()),*]));
            #[cfg(target_arch = "wasm32")]
            crate::data::refusal::raise_refusal(crate::data::refusal::Refusal { code: $code, arguments: vec![$($arg.into()),*] });
        }
    };
}
look_refusal! {
    missing(row: &'static str, key: String) = "E0751": "look row `{row}` key `{key}` is unavailable or undeclared; add it to `looks: [{row} => KEYS]` and bake its `looks of {row}` text";
}
scope_refusal! {
    sequence(file: &'static str, line: u32, column: u32) = "E0750": "scope sequence differs at {file}:{line}:{column}; call every scope in every present, in one order; put the condition inside the scope; for a scope per entity use `each`";
}

#[cfg(debug_assertions)]
impl crate::Sim {
    /// Breaks a behaviour of `present` on purpose, for a check to refuse.
    #[doc(hidden)]
    pub fn seed_present(&self, seed: PresentSeed) {
        self.scopes.seed(seed);
    }
}

#[cfg(debug_assertions)]
impl Scopes {
    pub(super) fn seed_scope_work(&mut self, group: usize, key: u32) {
        if self.fault(PresentFault::ReinsertScope) {
            let entry = self.groups[group].scopes.entry(key);
            let old = entry.take();
            *entry = std::hint::black_box(old);
            self.count(|c| c.scope_slots = c.scope_slots.saturating_add(2));
        }
        if self.fault(PresentFault::DenseScopes) {
            let mut dense = vec![false; key as usize + 1];
            dense[key as usize] = true;
            self.count(|c| {
                c.scope_slots = c
                    .scope_slots
                    .saturating_add(std::hint::black_box(dense).len() as u64)
            });
        }
    }
    /// Last presented revision, or zero when the next present runs every scope.
    pub(crate) fn since(&self) -> Revision {
        match self.stale {
            true => Revision(0),
            false => self.since,
        }
    }
}

/// Reads only dependencies whose deadline crossed since the last published present.
/// The callback is installed by `Read::before`, so an unused read links no selector.
pub(crate) fn wake_due(
    scopes: &Scopes,
    read: &Read<'_>,
    group: Option<usize>,
    targets: &mut Vec<u32>,
) -> Option<Dep> {
    let now = crate::read::tick_key(read.world.tick());
    let prior = crate::read::tick_key(scopes.tick);
    let Some(group) = group else {
        return scopes.outside.other.iter().copied().find(|dep| {
            scopes.count(|c| c.user_steps += 1);
            matches!(dep, Dep::Before(tick) if prior < *tick && *tick <= now)
        });
    };
    let users = &scopes.groups[group].users;
    #[cfg(debug_assertions)]
    let before = users.comparisons();
    let start = Dep::Before(crate::read::tick_key(crate::Tick(
        scopes.tick.0.saturating_add(1),
    )));
    if scopes.fault(PresentFault::ScanResourceUsers) {
        for (dep, key) in users.keys() {
            scopes.count(|c| c.user_steps += 1);
            if matches!(dep, Dep::Before(tick) if prior < *tick && *tick <= now) {
                targets.push(*key);
            }
        }
    } else {
        for ((dep, key), _) in users.range_from(&(start, 0)) {
            scopes.count(|c| c.user_steps += 1);
            match dep {
                Dep::Before(tick) if *tick <= now => targets.push(*key),
                _ => break,
            }
        }
    }
    #[cfg(debug_assertions)]
    scopes.count(|c| c.user_steps += users.comparisons() - before);
    None
}

/// Adds or removes one scope's reads from the per-column and per-kind counts.
pub(super) fn change_reads(
    columns: &mut [[u32; 3]],
    kinds: &mut [u32],
    reads: &Dependencies,
    add: bool,
) {
    let change = |count: &mut u32| {
        if add {
            *count += 1;
        } else {
            *count -= 1;
        }
    };
    for (word, mut bits) in reads.words().enumerate() {
        while bits != 0 {
            change(&mut columns[word * 64 + bits.trailing_zeros() as usize][0]);
            bits &= bits - 1;
        }
    }
    for dep in &reads.other {
        if let Some(slot) = dep.column() {
            change(&mut columns[slot][dep.kind() + 1]);
        }
        change(&mut kinds[dep.kind()]);
        if let Dep::Resource(slot) = dep {
            change(&mut kinds[9 + slot]);
        }
    }
}
