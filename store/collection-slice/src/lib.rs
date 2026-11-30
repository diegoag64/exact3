//! Collection Engine vertical slice over `store/api::Store` (LLP 1192 D2, LLP 1172.026).
#![forbid(unsafe_code)]

mod codec;
use codec::*;
use exact_engine_wire::{BudgetError, DecodeBudget};
use exact_store_api::{Batch, Durability, Operation, Range, Refusal, Store};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Bound,
};

pub type Fields = BTreeMap<String, String>;

const NEXT_OP_SEQ_KEY: &[u8] = b"m/next_op_seq";
pub const DEFAULT_MAX_PENDING_OPS: usize = 4_096;
pub const DEFAULT_MAX_IDENTITY_ENTRIES: usize = 65_536;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CollectionLimits {
    pub max_pending_ops: usize,
    pub max_pending_bytes: usize,
    pub max_identity_entries: usize,
}

impl CollectionLimits {
    pub fn from_budget(budget: &DecodeBudget) -> Self {
        Self {
            max_pending_ops: DEFAULT_MAX_PENDING_OPS,
            max_pending_bytes: budget.max_bytes,
            max_identity_entries: DEFAULT_MAX_IDENTITY_ENTRIES,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// Stable UI identity preserved across optimistic insert -> `confirm` rekey and restart.
    pub stable_id: String,
    /// Current canonical storage key (`temp_id` while optimistic, `server_id` once confirmed).
    pub id: String,
    pub fields: Fields,
    pub pending: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OutboxOp {
    Insert { temp_id: String, fields: Fields },
    Patch { target_id: String, fields: Fields },
    Remove { target_id: String },
}

/// Ordered follower mutation applied atomically alongside a follower cursor so
/// delete-then-reinsert and insert-then-delete coalesce in exact event order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FollowerChange {
    Upsert { id: String, fields: Fields },
    Remove { id: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexSpec {
    pub name: String,
    pub field: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResidentState {
    Ready { count: usize },
    Overflowed { bound: usize, actual: usize },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MutationMetrics {
    pub index_key_writes: usize,
    pub row_key_writes: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CollectionError {
    Store(Refusal),
    UnknownOp(u64),
    PredecessorPending { op_seq: u64, predecessor_seq: u64 },
    Overflowed { bound: usize, actual: usize },
    SequenceExhausted,
    Budget(BudgetError),
    AliasCycle,
    CorruptRecord(&'static str),
}

impl From<Refusal> for CollectionError {
    fn from(r: Refusal) -> Self {
        Self::Store(r)
    }
}

impl From<BudgetError> for CollectionError {
    fn from(b: BudgetError) -> Self {
        Self::Budget(b)
    }
}

/// Collection engine built over `store/api::Store` maintaining secondary indexes
/// (including empty-string entries for missing fields so indexed windows stream in
/// O(limit) memory with exact ordering parity), durable causal outbox, persisted
/// monotonic sequence, flattened durable alias & stable-ID rekeying, pre-commit
/// budget validation, bounded resident admission, and ordered follower-cursor batches.
pub struct Collection<S: Store> {
    store: S,
    indexes: Vec<IndexSpec>,
    budget: DecodeBudget,
    limits: CollectionLimits,
    next_op_seq: u64,
    pending_ops: usize,
    pending_bytes: usize,
    /// Durable flattened `temp_id -> server_id` alias map.
    aliases: BTreeMap<String, String>,
    /// Durable `server_id -> stable_id` map preserving UI identity across restart.
    stable_ids: BTreeMap<String, String>,
    resident_bound: Option<usize>,
    resident_snapshot: Vec<Row>,
    resident_state: ResidentState,
}

impl<S: Store> Collection<S> {
    pub fn open(
        store: S,
        indexes: Vec<IndexSpec>,
        resident_bound: Option<usize>,
    ) -> Result<Self, CollectionError> {
        let budget = DecodeBudget::default();
        let limits = CollectionLimits::from_budget(&budget);
        Self::open_with_limits(store, indexes, resident_bound, budget, limits)
    }

    pub fn open_with_budget(
        store: S,
        indexes: Vec<IndexSpec>,
        resident_bound: Option<usize>,
        budget: DecodeBudget,
    ) -> Result<Self, CollectionError> {
        let limits = CollectionLimits::from_budget(&budget);
        Self::open_with_limits(store, indexes, resident_bound, budget, limits)
    }

    pub fn open_with_limits(
        store: S,
        indexes: Vec<IndexSpec>,
        resident_bound: Option<usize>,
        budget: DecodeBudget,
        limits: CollectionLimits,
    ) -> Result<Self, CollectionError> {
        let mut next_op_seq = 1u64;
        if let Some(raw) = store.get(NEXT_OP_SEQ_KEY)? {
            let bytes: [u8; 8] = raw
                .as_slice()
                .try_into()
                .map_err(|_| CollectionError::CorruptRecord("corrupt next_op_seq"))?;
            next_op_seq = u64::from_be_bytes(bytes).max(1);
        }

        let mut pending_ops = 0usize;
        let mut pending_bytes = 0usize;
        let mut scan_err: Option<CollectionError> = None;
        store.range(
            Range {
                lo: Bound::Included(b"o/"),
                hi: Bound::Excluded(b"o0"),
                limit: limits.max_pending_ops.saturating_add(1),
                reverse: false,
            },
            &mut |k, v| {
                if pending_ops >= limits.max_pending_ops {
                    scan_err = Some(
                        BudgetError {
                            field: "max_pending_ops",
                            value: pending_ops + 1,
                            limit: limits.max_pending_ops,
                        }
                        .into(),
                    );
                    return false;
                }
                pending_bytes = pending_bytes.saturating_add(v.len());
                if pending_bytes > limits.max_pending_bytes {
                    scan_err = Some(
                        BudgetError {
                            field: "max_pending_bytes",
                            value: pending_bytes,
                            limit: limits.max_pending_bytes,
                        }
                        .into(),
                    );
                    return false;
                }
                if k.len() != 10 {
                    scan_err = Some(CollectionError::CorruptRecord("bad outbox key length"));
                    return false;
                }
                if let Err(e) = decode_op(v, &budget) {
                    scan_err = Some(e);
                    return false;
                }
                pending_ops += 1;
                let seq = u64::from_be_bytes(k[2..10].try_into().unwrap());
                if let Some(after) = seq.checked_add(1) {
                    next_op_seq = next_op_seq.max(after);
                } else {
                    scan_err = Some(CollectionError::SequenceExhausted);
                    return false;
                }
                true
            },
        )?;
        if let Some(e) = scan_err {
            return Err(e);
        }

        let mut aliases = BTreeMap::new();
        store.range(
            Range {
                lo: Bound::Included(b"a/"),
                hi: Bound::Excluded(b"a0"),
                limit: limits.max_identity_entries.saturating_add(1),
                reverse: false,
            },
            &mut |k, v| {
                if aliases.len() >= limits.max_identity_entries {
                    scan_err = Some(
                        BudgetError {
                            field: "max_identity_entries",
                            value: aliases.len() + 1,
                            limit: limits.max_identity_entries,
                        }
                        .into(),
                    );
                    return false;
                }
                if let Err(e) = budget
                    .check_text(k.len().saturating_sub(2))
                    .and_then(|()| budget.check_text(v.len()))
                {
                    scan_err = Some(e.into());
                    return false;
                }
                match (std::str::from_utf8(&k[2..]), std::str::from_utf8(v)) {
                    (Ok(tmp), Ok(srv)) if !tmp.is_empty() && !srv.is_empty() && tmp != srv => {
                        aliases.insert(tmp.to_string(), srv.to_string());
                        true
                    }
                    _ => {
                        scan_err = Some(CollectionError::CorruptRecord("corrupt alias entry"));
                        false
                    }
                }
            },
        )?;
        if let Some(e) = scan_err {
            return Err(e);
        }

        let mut stable_ids = BTreeMap::new();
        store.range(
            Range {
                lo: Bound::Included(b"s/"),
                hi: Bound::Excluded(b"s0"),
                limit: limits.max_identity_entries.saturating_add(1),
                reverse: false,
            },
            &mut |k, v| {
                if stable_ids.len() >= limits.max_identity_entries {
                    scan_err = Some(
                        BudgetError {
                            field: "max_identity_entries",
                            value: stable_ids.len() + 1,
                            limit: limits.max_identity_entries,
                        }
                        .into(),
                    );
                    return false;
                }
                if let Err(e) = budget
                    .check_text(k.len().saturating_sub(2))
                    .and_then(|()| budget.check_text(v.len()))
                {
                    scan_err = Some(e.into());
                    return false;
                }
                match (std::str::from_utf8(&k[2..]), std::str::from_utf8(v)) {
                    (Ok(srv), Ok(stable)) if !srv.is_empty() && !stable.is_empty() => {
                        stable_ids.insert(srv.to_string(), stable.to_string());
                        true
                    }
                    _ => {
                        scan_err = Some(CollectionError::CorruptRecord("corrupt stable_id entry"));
                        false
                    }
                }
            },
        )?;
        if let Some(e) = scan_err {
            return Err(e);
        }

        let mut col = Self {
            store,
            indexes,
            budget,
            limits,
            next_op_seq,
            pending_ops,
            pending_bytes,
            aliases,
            stable_ids,
            resident_bound,
            resident_snapshot: Vec::new(),
            resident_state: ResidentState::Ready { count: 0 },
        };
        // Validate loaded aliases are acyclic.
        for key in col.aliases.keys() {
            let _ = col.resolve_id(key)?;
        }
        if resident_bound.is_some() {
            col.refresh_resident()?;
        }
        Ok(col)
    }

    pub fn store(&self) -> &S {
        &self.store
    }

    pub fn into_store(self) -> S {
        self.store
    }

    pub fn resident_state(&self) -> ResidentState {
        self.resident_state
    }

    pub fn resident_snapshot(&self) -> &[Row] {
        &self.resident_snapshot
    }

    pub fn resident_rows(&self) -> Result<&[Row], CollectionError> {
        match self.resident_state {
            ResidentState::Ready { .. } => Ok(&self.resident_snapshot),
            ResidentState::Overflowed { bound, actual } => {
                Err(CollectionError::Overflowed { bound, actual })
            }
        }
    }

    /// Resolves any retired temporary ID through durable rekey aliases, explicitly
    /// rejecting cycles or chains exceeding 32 hops.
    pub fn resolve_id(&self, id: &str) -> Result<String, CollectionError> {
        let mut cur = id;
        let mut visited: BTreeSet<&str> = BTreeSet::new();
        for _ in 0..=32 {
            if !visited.insert(cur) {
                return Err(CollectionError::AliasCycle);
            }
            if let Some(next) = self.aliases.get(cur) {
                cur = next.as_str();
            } else {
                return Ok(cur.to_string());
            }
        }
        Err(CollectionError::AliasCycle)
    }

    fn stable_id_for(&self, id: &str) -> String {
        self.stable_ids
            .get(id)
            .cloned()
            .unwrap_or_else(|| id.to_string())
    }

    fn check_not_overflowed_for_growth(&self, adds_row: bool) -> Result<(), CollectionError> {
        if adds_row {
            if let ResidentState::Overflowed { bound, actual } = self.resident_state {
                return Err(CollectionError::Overflowed { bound, actual });
            }
        }
        Ok(())
    }

    /// Upserts a confirmed row directly, resolving any active alias first, validating
    /// budgets BEFORE committing, and updating ONLY secondary indexes whose indexed
    /// field values actually changed.
    pub fn upsert_confirmed(
        &mut self,
        id: &str,
        fields: Fields,
        durability: Durability,
    ) -> Result<MutationMetrics, CollectionError> {
        validate_id(id, &self.budget)?;
        let canonical = self.resolve_id(id)?;
        let encoded = validate_fields(&fields, &self.budget)?;
        let prev = self
            .store
            .get(&confirmed_key(&canonical))?
            .map(|v| decode_fields(v.as_slice(), &self.budget))
            .transpose()?;
        self.check_not_overflowed_for_growth(prev.is_none())?;
        let mut ops = Vec::new();
        let mut metrics = MutationMetrics::default();
        self.diff_index_keys(
            &mut ops,
            &canonical,
            prev.as_ref(),
            Some(&fields),
            &mut metrics,
        );
        ops.push(Operation::Put(confirmed_key(&canonical), encoded));
        metrics.row_key_writes += 1;
        let batch = Batch::new(ops)?;
        self.store.commit(&batch, durability)?;
        if self.resident_bound.is_some() {
            self.refresh_resident()?;
        }
        Ok(metrics)
    }

    /// Atomically commits ordered follower row changes AND a follower cursor in one
    /// `Store::commit` batch, resolving active aliases before coalescing repeated
    /// mutations to the same canonical row in exact event order and validating every
    /// row BEFORE committing.
    pub fn commit_follower_batch(
        &mut self,
        cursor_name: &str,
        cursor_value: &[u8],
        changes: &[FollowerChange],
        durability: Durability,
    ) -> Result<MutationMetrics, CollectionError> {
        validate_id(cursor_name, &self.budget)?;
        self.budget.check_bytes(cursor_value.len())?;

        // Coalesce in exact event order by canonical ID (supports delete-then-reinsert
        // AND insert-then-delete, including updates arriving through retired aliases).
        let mut final_states: BTreeMap<String, Option<(Fields, Vec<u8>)>> = BTreeMap::new();
        for change in changes {
            match change {
                FollowerChange::Upsert { id, fields } => {
                    validate_id(id, &self.budget)?;
                    let canonical = self.resolve_id(id)?;
                    let encoded = validate_fields(fields, &self.budget)?;
                    final_states.insert(canonical, Some((fields.clone(), encoded)));
                }
                FollowerChange::Remove { id } => {
                    validate_id(id, &self.budget)?;
                    let canonical = self.resolve_id(id)?;
                    final_states.insert(canonical, None);
                }
            }
        }

        let mut prev_states: BTreeMap<String, Option<Fields>> = BTreeMap::new();
        let mut net_growth: isize = 0;
        for (id, next) in &final_states {
            let prev = self
                .store
                .get(&confirmed_key(id))?
                .map(|v| decode_fields(v.as_slice(), &self.budget))
                .transpose()?;
            match (&prev, next) {
                (None, Some(_)) => net_growth += 1,
                (Some(_), None) => net_growth -= 1,
                _ => {}
            }
            prev_states.insert(id.clone(), prev);
        }
        self.check_not_overflowed_for_growth(net_growth > 0)?;

        let mut ops = Vec::new();
        let mut metrics = MutationMetrics::default();
        let mut alias_deletes: Vec<String> = Vec::new();
        let mut stable_deletes: Vec<String> = Vec::new();
        let has_removals = final_states.values().any(Option::is_none);
        let pending_raw_ids: BTreeSet<String> = if has_removals {
            self.load_outbox_with_seq()?
                .into_iter()
                .map(|(_, op)| op_raw_id(&op).to_string())
                .collect()
        } else {
            BTreeSet::new()
        };
        for (id, next) in &final_states {
            let prev = prev_states.get(id).and_then(Option::as_ref);
            match (prev, next.as_ref()) {
                (None, None) => {}
                (prev_opt, Some((next_fields, encoded))) => {
                    self.diff_index_keys(&mut ops, id, prev_opt, Some(next_fields), &mut metrics);
                    ops.push(Operation::Put(confirmed_key(id), encoded.clone()));
                    metrics.row_key_writes += 1;
                }
                (Some(prev_fields), None) => {
                    self.diff_index_keys(&mut ops, id, Some(prev_fields), None, &mut metrics);
                    ops.push(Operation::Delete(confirmed_key(id)));
                    metrics.row_key_writes += 1;
                    // Reclaim identity entries for follower-removed rows ONLY when no
                    // pending outbox op references either the canonical row OR any of its
                    // retired aliases (otherwise a pending canonical-ID op could later
                    // recreate the row under its retained stable_id while a freed temp_id
                    // gets reused for a second row with the same stable_id).
                    let has_pending_ref = pending_raw_ids.contains(id)
                        || self
                            .aliases
                            .iter()
                            .any(|(tmp, dst)| dst == id && pending_raw_ids.contains(tmp));
                    if !has_pending_ref {
                        for (tmp, dst) in &self.aliases {
                            if dst == id {
                                ops.push(Operation::Delete(alias_key(tmp)));
                                alias_deletes.push(tmp.clone());
                            }
                        }
                        if self.stable_ids.contains_key(id) {
                            ops.push(Operation::Delete(stable_key(id)));
                            stable_deletes.push(id.clone());
                        }
                    }
                }
            }
        }
        ops.push(Operation::Put(
            cursor_key(cursor_name),
            cursor_value.to_vec(),
        ));
        let batch = Batch::new(ops)?;
        self.store.commit(&batch, durability)?;
        for tmp in alias_deletes {
            self.aliases.remove(&tmp);
        }
        for id in stable_deletes {
            self.stable_ids.remove(&id);
        }
        if self.resident_bound.is_some() {
            self.refresh_resident()?;
        }
        Ok(metrics)
    }

    pub fn follower_cursor(&self, cursor_name: &str) -> Result<Option<Vec<u8>>, CollectionError> {
        Ok(self
            .store
            .get(&cursor_key(cursor_name))?
            .map(|v| v.as_slice().to_vec()))
    }

    /// Appends an optimistic `Insert`, `Patch`, or `Remove` op to the durable outbox
    /// after validating IDs, field budgets, alias collisions, and pending-outbox limits
    /// BEFORE committing.
    pub fn enqueue_outbox(
        &mut self,
        op: OutboxOp,
        durability: Durability,
    ) -> Result<u64, CollectionError> {
        let encoded = validate_op(&op, &self.budget)?;
        if let OutboxOp::Insert { temp_id, .. } = &op {
            if self.aliases.contains_key(temp_id) {
                return Err(CollectionError::CorruptRecord(
                    "temp_id is already retired as an active alias",
                ));
            }
        }
        let is_insert = matches!(op, OutboxOp::Insert { .. });
        self.check_not_overflowed_for_growth(is_insert)?;
        if self.pending_ops >= self.limits.max_pending_ops {
            return Err(BudgetError {
                field: "max_pending_ops",
                value: self.pending_ops + 1,
                limit: self.limits.max_pending_ops,
            }
            .into());
        }
        let next_pending_bytes = self.pending_bytes.saturating_add(encoded.len());
        if next_pending_bytes > self.limits.max_pending_bytes {
            return Err(BudgetError {
                field: "max_pending_bytes",
                value: next_pending_bytes,
                limit: self.limits.max_pending_bytes,
            }
            .into());
        }
        let seq = self.next_op_seq;
        let next = seq
            .checked_add(1)
            .ok_or(CollectionError::SequenceExhausted)?;
        let batch = Batch::new([
            Operation::Put(outbox_key(seq), encoded),
            Operation::Put(NEXT_OP_SEQ_KEY.to_vec(), next.to_be_bytes().to_vec()),
        ])?;
        self.store.commit(&batch, durability)?;
        self.next_op_seq = next;
        self.pending_ops += 1;
        self.pending_bytes = next_pending_bytes;
        if self.resident_bound.is_some() {
            self.refresh_resident()?;
        }
        Ok(seq)
    }

    /// Confirms an outbox op atomically after enforcing:
    /// 1. Per-entity causal order: refuses if an earlier outbox op (`seq < op_seq`)
    ///    targets the same entity (`PredecessorPending`).
    /// 2. Pre-commit budget/ID validation and acyclic flattened alias persistence.
    /// 3. Alias cleanup on `Remove` and post-commit in-memory map updates.
    pub fn confirm_outbox(
        &mut self,
        op_seq: u64,
        server_id: Option<&str>,
        confirmed_fields: Option<Fields>,
        durability: Durability,
    ) -> Result<MutationMetrics, CollectionError> {
        if let Some(srv) = server_id {
            validate_id(srv, &self.budget)?;
        }
        let raw = self
            .store
            .get(&outbox_key(op_seq))?
            .ok_or(CollectionError::UnknownOp(op_seq))?;
        let raw_len = raw.len();
        let op = decode_op(raw.as_slice(), &self.budget)?;
        let op_raw_target = op_raw_id(&op);
        let op_resolved_target = self.resolve_id(op_raw_target)?;
        let op_resolved_dest = server_id.map(|srv| self.resolve_id(srv)).transpose()?;

        // Enforce per-entity causal order: no earlier pending op may target either
        // the source entity OR the resolved merge/rekey destination entity.
        let outbox = self.load_outbox_with_seq()?;
        for (pred_seq, pred_op) in &outbox {
            if *pred_seq >= op_seq {
                break;
            }
            let pred_raw = op_raw_id(pred_op);
            let pred_resolved = self.resolve_id(pred_raw)?;
            let touches_source = pred_raw == op_raw_target
                || pred_resolved == op_resolved_target
                || pred_raw == op_resolved_target
                || pred_resolved == op_raw_target;
            let touches_dest = op_resolved_dest.as_deref().is_some_and(|dest| {
                pred_raw == dest
                    || pred_resolved == dest
                    || server_id.is_some_and(|srv| pred_raw == srv || pred_resolved == srv)
            });
            if touches_source || touches_dest {
                return Err(CollectionError::PredecessorPending {
                    op_seq,
                    predecessor_seq: *pred_seq,
                });
            }
        }

        let mut ops = Vec::new();
        let mut metrics = MutationMetrics::default();
        let mut alias_updates: Vec<(String, String)> = Vec::new();
        let mut alias_deletes: Vec<String> = Vec::new();
        let mut new_stable: Option<(String, String)> = None;
        let mut delete_stable: Option<String> = None;

        ops.push(Operation::Delete(outbox_key(op_seq)));

        let plan_rekey = |src: &str,
                          canonical_dst: &str,
                          dst_row_exists: bool,
                          ops: &mut Vec<Operation>,
                          alias_updates: &mut Vec<(String, String)>,
                          new_stable: &mut Option<(String, String)>,
                          delete_stable: &mut Option<String>|
         -> Result<(), CollectionError> {
            if canonical_dst == src {
                return Err(CollectionError::AliasCycle);
            }
            let new_alias_entries = usize::from(!self.aliases.contains_key(src));
            if self.aliases.len() + new_alias_entries > self.limits.max_identity_entries {
                return Err(BudgetError {
                    field: "max_identity_entries",
                    value: self.aliases.len() + new_alias_entries,
                    limit: self.limits.max_identity_entries,
                }
                .into());
            }
            let removes_src_stable = self.stable_ids.contains_key(src);
            // If the canonical destination row already exists (even with an implicit
            // stable ID not yet stored in `s/`), preserve its identity on merge!
            let adds_dst_stable = !dst_row_exists && !self.stable_ids.contains_key(canonical_dst);
            let next_stable_len = self
                .stable_ids
                .len()
                .saturating_sub(usize::from(removes_src_stable))
                .saturating_add(usize::from(adds_dst_stable));
            if next_stable_len > self.limits.max_identity_entries {
                return Err(BudgetError {
                    field: "max_identity_entries",
                    value: next_stable_len,
                    limit: self.limits.max_identity_entries,
                }
                .into());
            }
            let stable = self.stable_id_for(src);
            // Flatten all existing aliases currently pointing to `src` so chains stay depth 1.
            for (k, v) in &self.aliases {
                if v == src {
                    ops.push(Operation::Put(
                        alias_key(k),
                        canonical_dst.as_bytes().to_vec(),
                    ));
                    alias_updates.push((k.clone(), canonical_dst.to_string()));
                }
            }
            ops.push(Operation::Put(
                alias_key(src),
                canonical_dst.as_bytes().to_vec(),
            ));
            alias_updates.push((src.to_string(), canonical_dst.to_string()));
            // Move the stable mapping from `src` to `canonical_dst` without leaking `s/<src>`
            // or churning an existing canonical row's explicit or implicit stable identity.
            if removes_src_stable {
                ops.push(Operation::Delete(stable_key(src)));
                *delete_stable = Some(src.to_string());
            }
            if adds_dst_stable {
                ops.push(Operation::Put(
                    stable_key(canonical_dst),
                    stable.as_bytes().to_vec(),
                ));
                *new_stable = Some((canonical_dst.to_string(), stable));
            }
            Ok(())
        };

        match op {
            OutboxOp::Insert { temp_id, fields } => {
                // Canonicalize destination ONCE before row/index/alias writes so storage
                // and alias maps never disagree when `server_id` is itself already aliased.
                let final_id = match &op_resolved_dest {
                    Some(dest) => dest.clone(),
                    None => self.resolve_id(&temp_id)?,
                };
                let final_fields = confirmed_fields.unwrap_or(fields);
                let encoded = validate_fields(&final_fields, &self.budget)?;
                let prev = self
                    .store
                    .get(&confirmed_key(&final_id))?
                    .map(|v| decode_fields(v.as_slice(), &self.budget))
                    .transpose()?;
                let dst_row_exists = prev.is_some();
                self.diff_index_keys(
                    &mut ops,
                    &final_id,
                    prev.as_ref(),
                    Some(&final_fields),
                    &mut metrics,
                );
                ops.push(Operation::Put(confirmed_key(&final_id), encoded));
                metrics.row_key_writes += 1;
                if final_id != temp_id {
                    plan_rekey(
                        &temp_id,
                        &final_id,
                        dst_row_exists,
                        &mut ops,
                        &mut alias_updates,
                        &mut new_stable,
                        &mut delete_stable,
                    )?;
                }
            }
            OutboxOp::Patch { target_id, fields } => {
                let resolved_target = self.resolve_id(&target_id)?;
                let final_id = match &op_resolved_dest {
                    Some(dest) => dest.clone(),
                    None => resolved_target.clone(),
                };
                let prev_target = self
                    .store
                    .get(&confirmed_key(&resolved_target))?
                    .map(|v| decode_fields(v.as_slice(), &self.budget))
                    .transpose()?;
                let prev_final = if final_id == resolved_target {
                    prev_target.clone()
                } else {
                    self.store
                        .get(&confirmed_key(&final_id))?
                        .map(|v| decode_fields(v.as_slice(), &self.budget))
                        .transpose()?
                };
                let dst_row_exists = prev_final.is_some();
                let mut merged = prev_target
                    .clone()
                    .or_else(|| prev_final.clone())
                    .unwrap_or_default();
                if let Some(confirmed) = confirmed_fields {
                    merged = confirmed;
                } else {
                    for (k, v) in fields {
                        merged.insert(k, v);
                    }
                }
                let encoded = validate_fields(&merged, &self.budget)?;
                if final_id != resolved_target {
                    if let Some(old_fields) = &prev_target {
                        self.diff_index_keys(
                            &mut ops,
                            &resolved_target,
                            Some(old_fields),
                            None,
                            &mut metrics,
                        );
                        ops.push(Operation::Delete(confirmed_key(&resolved_target)));
                        metrics.row_key_writes += 1;
                    }
                    plan_rekey(
                        &resolved_target,
                        &final_id,
                        dst_row_exists,
                        &mut ops,
                        &mut alias_updates,
                        &mut new_stable,
                        &mut delete_stable,
                    )?;
                }
                self.diff_index_keys(
                    &mut ops,
                    &final_id,
                    prev_final.as_ref(),
                    Some(&merged),
                    &mut metrics,
                );
                ops.push(Operation::Put(confirmed_key(&final_id), encoded));
                metrics.row_key_writes += 1;
            }
            OutboxOp::Remove { target_id } => {
                let resolved_target = self.resolve_id(&target_id)?;
                if let Some(dest) = &op_resolved_dest {
                    if dest != &resolved_target {
                        return Err(CollectionError::CorruptRecord(
                            "remove confirmation server_id disagrees with target",
                        ));
                    }
                }
                if let Some(prev) = self
                    .store
                    .get(&confirmed_key(&resolved_target))?
                    .map(|v| decode_fields(v.as_slice(), &self.budget))
                    .transpose()?
                {
                    self.diff_index_keys(
                        &mut ops,
                        &resolved_target,
                        Some(&prev),
                        None,
                        &mut metrics,
                    );
                    ops.push(Operation::Delete(confirmed_key(&resolved_target)));
                    metrics.row_key_writes += 1;
                }
                // Reclaim identity entries only when no remaining pending outbox op
                // references the canonical row or any of its retired aliases; otherwise
                // surviving pending ops lose alias resolution and the freed temp_id can
                // be reused prematurely.
                let mut has_pending_ref = false;
                for (other_seq, other_op) in &outbox {
                    if *other_seq == op_seq {
                        continue;
                    }
                    let other_raw = op_raw_id(other_op);
                    if other_raw == resolved_target
                        || self.resolve_id(other_raw)? == resolved_target
                    {
                        has_pending_ref = true;
                        break;
                    }
                }
                if !has_pending_ref {
                    if self.stable_ids.contains_key(&resolved_target) {
                        ops.push(Operation::Delete(stable_key(&resolved_target)));
                        delete_stable = Some(resolved_target.clone());
                    }
                    for (tmp, dst) in &self.aliases {
                        if dst == &resolved_target {
                            ops.push(Operation::Delete(alias_key(tmp)));
                            alias_deletes.push(tmp.clone());
                        }
                    }
                }
            }
        }

        let batch = Batch::new(ops)?;
        self.store.commit(&batch, durability)?;

        // Update in-memory bookkeeping ONLY after `store.commit` succeeds.
        self.pending_ops = self.pending_ops.saturating_sub(1);
        self.pending_bytes = self.pending_bytes.saturating_sub(raw_len);
        for (tmp, srv) in alias_updates {
            self.aliases.insert(tmp, srv);
        }
        for tmp in alias_deletes {
            self.aliases.remove(&tmp);
        }
        if let Some(srv) = delete_stable {
            self.stable_ids.remove(&srv);
        }
        if let Some((srv, stable)) = new_stable {
            self.stable_ids.insert(srv, stable);
        }

        if self.resident_bound.is_some() {
            self.refresh_resident()?;
        }
        Ok(metrics)
    }

    fn load_outbox_with_seq(&self) -> Result<Vec<(u64, OutboxOp)>, CollectionError> {
        let mut outbox = Vec::new();
        let mut scan_err: Option<CollectionError> = None;
        self.store.range(
            Range {
                lo: Bound::Included(b"o/"),
                hi: Bound::Excluded(b"o0"),
                limit: self.limits.max_pending_ops.saturating_add(1),
                reverse: false,
            },
            &mut |k, v| {
                if k.len() != 10 {
                    scan_err = Some(CollectionError::CorruptRecord("bad outbox key length"));
                    return false;
                }
                let seq = u64::from_be_bytes(k[2..10].try_into().unwrap());
                match decode_op(v, &self.budget) {
                    Ok(op) => {
                        outbox.push((seq, op));
                        true
                    }
                    Err(e) => {
                        scan_err = Some(e);
                        false
                    }
                }
            },
        )?;
        if let Some(e) = scan_err {
            return Err(e);
        }
        Ok(outbox)
    }

    /// Evaluates effective rows (`confirmed ⊕ ordered_outbox_ops`) fail-closed,
    /// resolving rekey aliases for dependent `Patch`/`Remove` ops, ordered by
    /// `index_name` (or by primary ID).
    pub fn effective_rows(&self, index_name: Option<&str>) -> Result<Vec<Row>, CollectionError> {
        let mut rows: BTreeMap<String, (Fields, bool)> = BTreeMap::new();
        let mut scan_err: Option<CollectionError> = None;
        self.store.range(
            Range {
                lo: Bound::Included(b"c/"),
                hi: Bound::Excluded(b"c0"),
                limit: usize::MAX,
                reverse: false,
            },
            &mut |k, v| {
                let id = match std::str::from_utf8(&k[2..]) {
                    Ok(s) if !s.is_empty() => s.to_string(),
                    _ => {
                        scan_err = Some(CollectionError::CorruptRecord("corrupt confirmed key"));
                        return false;
                    }
                };
                match decode_fields(v, &self.budget) {
                    Ok(fields) => {
                        rows.insert(id, (fields, false));
                        true
                    }
                    Err(e) => {
                        scan_err = Some(e);
                        false
                    }
                }
            },
        )?;
        if let Some(e) = scan_err {
            return Err(e);
        }

        for (_, op) in self.load_outbox_with_seq()? {
            match op {
                OutboxOp::Insert { temp_id, fields } => {
                    let id = self.resolve_id(&temp_id)?;
                    rows.insert(id, (fields, true));
                }
                OutboxOp::Patch { target_id, fields } => {
                    let id = self.resolve_id(&target_id)?;
                    if let Some((existing, pending)) = rows.get_mut(&id) {
                        for (k, v) in fields {
                            existing.insert(k, v);
                        }
                        *pending = true;
                    }
                }
                OutboxOp::Remove { target_id } => {
                    let id = self.resolve_id(&target_id)?;
                    rows.remove(&id);
                }
            }
        }

        let sort_field = index_name.and_then(|name| {
            self.indexes
                .iter()
                .find(|spec| spec.name == name)
                .map(|spec| spec.field.as_str())
        });
        let mut result: Vec<Row> = rows
            .into_iter()
            .map(|(id, (fields, pending))| Row {
                stable_id: self.stable_id_for(&id),
                id,
                fields,
                pending,
            })
            .collect();
        if let Some(field) = sort_field {
            result.sort_by(|a, b| {
                let av = a.fields.get(field).map(String::as_str).unwrap_or("");
                let bv = b.fields.get(field).map(String::as_str).unwrap_or("");
                av.cmp(bv).then_with(|| a.id.cmp(&b.id))
            });
        }
        Ok(result)
    }

    /// Reads a window `[offset .. offset + limit)` plus effective total count.
    /// - Refuses immediately when `resident_state` is `Overflowed`.
    /// - When the outbox is empty, streams the requested slice directly from the
    ///   primary or secondary index in O(limit) memory (zero full-collection retention).
    pub fn window(
        &self,
        index_name: Option<&str>,
        offset: usize,
        limit: usize,
    ) -> Result<(Vec<Row>, usize), CollectionError> {
        if let ResidentState::Overflowed { bound, actual } = self.resident_state {
            return Err(CollectionError::Overflowed { bound, actual });
        }
        if self.pending_ops == 0 {
            if let Some(idx) = index_name {
                if self.indexes.iter().any(|s| s.name == idx) {
                    return self.window_from_index(idx, offset, limit);
                }
            }
            return self.window_from_confirmed(offset, limit);
        }
        let all = self.effective_rows(index_name)?;
        let total = all.len();
        let slice = all.into_iter().skip(offset).take(limit).collect();
        Ok((slice, total))
    }

    fn window_from_confirmed(
        &self,
        offset: usize,
        limit: usize,
    ) -> Result<(Vec<Row>, usize), CollectionError> {
        let mut total = 0usize;
        let mut slice = Vec::with_capacity(limit.min(1024));
        let mut scan_err: Option<CollectionError> = None;
        self.store.range(
            Range {
                lo: Bound::Included(b"c/"),
                hi: Bound::Excluded(b"c0"),
                limit: usize::MAX,
                reverse: false,
            },
            &mut |k, v| {
                let id = match std::str::from_utf8(&k[2..]) {
                    Ok(s) if !s.is_empty() => s,
                    _ => {
                        scan_err = Some(CollectionError::CorruptRecord("corrupt confirmed key"));
                        return false;
                    }
                };
                match decode_fields(v, &self.budget) {
                    Ok(fields) => {
                        if total >= offset && slice.len() < limit {
                            slice.push(Row {
                                stable_id: self.stable_id_for(id),
                                id: id.to_string(),
                                fields,
                                pending: false,
                            });
                        }
                        total += 1;
                        true
                    }
                    Err(e) => {
                        scan_err = Some(e);
                        false
                    }
                }
            },
        )?;
        if let Some(e) = scan_err {
            return Err(e);
        }
        Ok((slice, total))
    }

    /// Streams directly over the secondary index in O(limit) memory (every confirmed
    /// row is indexed, with missing fields stored under `""`, matching `effective_rows`
    /// ordering exactly).
    fn window_from_index(
        &self,
        index_name: &str,
        offset: usize,
        limit: usize,
    ) -> Result<(Vec<Row>, usize), CollectionError> {
        let prefix = index_prefix(index_name);
        let hi_owned = prefix_upper_bound(&prefix);
        let hi = match &hi_owned {
            Some(b) => Bound::Excluded(b.as_slice()),
            None => Bound::Unbounded,
        };
        let mut total = 0usize;
        let mut slice_ids: Vec<String> = Vec::with_capacity(limit.min(1024));
        let mut scan_err: Option<CollectionError> = None;
        self.store.range(
            Range {
                lo: Bound::Included(prefix.as_slice()),
                hi,
                limit: usize::MAX,
                reverse: false,
            },
            &mut |k, _| {
                let segs = match decode_escaped_segments(&k[2..]) {
                    Ok(s) if s.len() == 3 => s,
                    _ => {
                        scan_err = Some(CollectionError::CorruptRecord("corrupt index key"));
                        return false;
                    }
                };
                if total >= offset && slice_ids.len() < limit {
                    slice_ids.push(segs[2].clone());
                }
                total += 1;
                true
            },
        )?;
        if let Some(e) = scan_err {
            return Err(e);
        }

        let mut slice = Vec::with_capacity(slice_ids.len());
        for id in slice_ids {
            let raw = self
                .store
                .get(&confirmed_key(&id))?
                .ok_or(CollectionError::CorruptRecord("dangling index entry"))?;
            let fields = decode_fields(raw.as_slice(), &self.budget)?;
            slice.push(Row {
                stable_id: self.stable_id_for(&id),
                id,
                fields,
                pending: false,
            });
        }
        Ok((slice, total))
    }

    /// Counted prefix query: count of effective rows matching `(field, prefix)`.
    pub fn count_prefix(&self, field: &str, prefix: &str) -> Result<usize, CollectionError> {
        if let ResidentState::Overflowed { bound, actual } = self.resident_state {
            return Err(CollectionError::Overflowed { bound, actual });
        }
        let all = self.effective_rows(None)?;
        Ok(all
            .iter()
            .filter(|r| {
                r.fields
                    .get(field)
                    .is_some_and(|val| val.starts_with(prefix))
            })
            .count())
    }

    fn diff_index_keys(
        &self,
        ops: &mut Vec<Operation>,
        id: &str,
        prev: Option<&Fields>,
        next: Option<&Fields>,
        metrics: &mut MutationMetrics,
    ) {
        let mut touched_indexes = BTreeSet::new();
        for spec in &self.indexes {
            if !touched_indexes.insert(&spec.name) {
                continue;
            }
            // Index every confirmed row (missing field maps to "") so indexed windows
            // stream in O(limit) memory and agree 100% with `effective_rows` sorting.
            let old_val = prev.map(|f| f.get(&spec.field).map(String::as_str).unwrap_or(""));
            let new_val = next.map(|f| f.get(&spec.field).map(String::as_str).unwrap_or(""));
            if old_val == new_val {
                continue;
            }
            if let Some(v) = old_val {
                ops.push(Operation::Delete(index_key(&spec.name, v, id)));
                metrics.index_key_writes += 1;
            }
            if let Some(v) = new_val {
                ops.push(Operation::Put(index_key(&spec.name, v, id), Vec::new()));
                metrics.index_key_writes += 1;
            }
        }
    }

    /// Bounded resident refresh: stops scanning as soon as effective rows exceed
    /// `bound` (`bound + 1`) so crossing the bound NEVER materializes the entire
    /// store into RAM (LLP 1192 D2.2).
    fn refresh_resident(&mut self) -> Result<(), CollectionError> {
        let Some(bound) = self.resident_bound else {
            return Ok(());
        };
        let outbox = self.load_outbox_with_seq()?;
        let mut overlay: BTreeMap<String, Option<(Fields, bool)>> = BTreeMap::new();
        let mut removed_ids: BTreeSet<String> = BTreeSet::new();
        for (_, op) in &outbox {
            match op {
                OutboxOp::Insert { temp_id, fields } => {
                    let id = self.resolve_id(temp_id)?;
                    removed_ids.remove(&id);
                    overlay.insert(id, Some((fields.clone(), true)));
                }
                OutboxOp::Patch { target_id, fields } => {
                    let id = self.resolve_id(target_id)?;
                    if let Some(Some((existing, pending))) = overlay.get_mut(&id) {
                        for (k, v) in fields {
                            existing.insert(k.clone(), v.clone());
                        }
                        *pending = true;
                    } else if !removed_ids.contains(&id) {
                        if let Some(raw) = self.store.get(&confirmed_key(&id))? {
                            let mut existing = decode_fields(raw.as_slice(), &self.budget)?;
                            for (k, v) in fields {
                                existing.insert(k.clone(), v.clone());
                            }
                            overlay.insert(id, Some((existing, true)));
                        }
                    }
                }
                OutboxOp::Remove { target_id } => {
                    let id = self.resolve_id(target_id)?;
                    overlay.insert(id.clone(), None);
                    removed_ids.insert(id);
                }
            }
        }

        let mut rows: BTreeMap<String, (Fields, bool)> = BTreeMap::new();
        for (id, entry) in overlay {
            if let Some(val) = entry {
                if rows.len() >= bound {
                    self.resident_state = ResidentState::Overflowed {
                        bound,
                        actual: bound + 1,
                    };
                    return Ok(());
                }
                rows.insert(id, val);
            }
        }

        let mut scan_err: Option<CollectionError> = None;
        let mut overflowed = false;
        self.store.range(
            Range {
                lo: Bound::Included(b"c/"),
                hi: Bound::Excluded(b"c0"),
                limit: usize::MAX,
                reverse: false,
            },
            &mut |k, v| {
                let id = match std::str::from_utf8(&k[2..]) {
                    Ok(s) if !s.is_empty() => s,
                    _ => {
                        scan_err = Some(CollectionError::CorruptRecord("corrupt confirmed key"));
                        return false;
                    }
                };
                if removed_ids.contains(id) || rows.contains_key(id) {
                    return true;
                }
                if rows.len() >= bound {
                    overflowed = true;
                    return false;
                }
                match decode_fields(v, &self.budget) {
                    Ok(fields) => {
                        rows.insert(id.to_string(), (fields, false));
                        true
                    }
                    Err(e) => {
                        scan_err = Some(e);
                        false
                    }
                }
            },
        )?;
        if let Some(e) = scan_err {
            return Err(e);
        }
        if overflowed {
            self.resident_state = ResidentState::Overflowed {
                bound,
                actual: bound + 1,
            };
        } else {
            let snapshot: Vec<Row> = rows
                .into_iter()
                .map(|(id, (fields, pending))| Row {
                    stable_id: self.stable_id_for(&id),
                    id,
                    fields,
                    pending,
                })
                .collect();
            let count = snapshot.len();
            self.resident_snapshot = snapshot;
            self.resident_state = ResidentState::Ready { count };
        }
        Ok(())
    }
}
