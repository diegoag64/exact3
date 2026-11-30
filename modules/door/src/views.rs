//! Two-gate transactional native view commands (`view.send(cmd)`) and snapshot-only
//! published values for synchronous `measure` (LLP 1172.008 E2, E4).

use exact_module_schema::ViewReplayPolicy;
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use std::collections::{BTreeMap, BTreeSet};

/// Identity of a mounted native view incarnation targeted by `view.send(cmd)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ViewIncarnation {
    pub session_id: u64,
    pub generation: u64,
    pub view_id: u64,
    pub incarnation: u64,
}

/// Door-level recorded `view.send(cmd)` intent (Gate 1: commit acceptance).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewCommandIntent {
    pub command_seq: u64,
    pub target: ViewIncarnation,
    pub required_mount_revision: u64,
    pub command_name: String,
    pub payload: Json,
    pub replay: ViewReplayPolicy,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscardedViewCommand {
    pub command_seq: u64,
    pub target: ViewIncarnation,
    pub command_name: String,
    pub reason: String,
}

/// Manages Gate 1 (commit-acceptance recording), Gate 2 (mount-revision delivery),
/// incarnation retirement / plan reload discard, and closed replay semantics.
#[derive(Clone, Debug, Default)]
pub struct ViewCommandGate {
    next_seq: u64,
    /// Pending undelivered intents waiting for mount-revision acknowledgement.
    pending: Vec<ViewCommandIntent>,
    /// Journal of accepted intents eligible for checkpoint/journal rebuild replay.
    journal: Vec<ViewCommandIntent>,
    /// Retired view incarnations whose undelivered commands are immediately discarded.
    retired: BTreeSet<ViewIncarnation>,
    /// Turn-record log of discarded commands (P13, E4).
    discarded: Vec<DiscardedViewCommand>,
}

impl ViewCommandGate {
    /// Gate 1: records a `view.send(cmd)` intent only when its turn commit is accepted.
    /// If `commit_accepted == false`, nothing enters `pending` or `journal`.
    pub fn record_on_commit(
        &mut self,
        commit_accepted: bool,
        target: ViewIncarnation,
        required_mount_revision: u64,
        command_name: impl Into<String>,
        payload: Json,
        replay: ViewReplayPolicy,
    ) -> Option<ViewCommandIntent> {
        if !commit_accepted {
            return None;
        }
        let command_name = command_name.into();
        self.next_seq += 1;
        let intent = ViewCommandIntent {
            command_seq: self.next_seq,
            target,
            required_mount_revision,
            command_name: command_name.clone(),
            payload,
            replay,
        };
        if self.retired.contains(&target) {
            self.discarded.push(DiscardedViewCommand {
                command_seq: intent.command_seq,
                target,
                command_name,
                reason: "target incarnation retired before delivery".into(),
            });
            return None;
        }
        // CoalesceLatest replaces any older queued undelivered command of the same kind on this view.
        if replay == ViewReplayPolicy::CoalesceLatest {
            self.pending.retain(|existing| {
                !(existing.target == target
                    && existing.command_name == intent.command_name
                    && existing.replay == ViewReplayPolicy::CoalesceLatest)
            });
        }
        self.pending.push(intent.clone());
        self.journal.push(intent.clone());
        Some(intent)
    }

    /// Gate 2: releases commands whose `required_mount_revision <= acknowledged_revision`
    /// in order once the host acknowledges the mount revision (E4).
    pub fn acknowledge_mount_revision(
        &mut self,
        target: ViewIncarnation,
        acknowledged_revision: u64,
    ) -> Vec<ViewCommandIntent> {
        if self.retired.contains(&target) {
            return vec![];
        }
        let mut ready = Vec::new();
        let mut still_pending = Vec::new();
        for cmd in self.pending.drain(..) {
            if cmd.target == target && cmd.required_mount_revision <= acknowledged_revision {
                ready.push(cmd);
            } else {
                still_pending.push(cmd);
            }
        }
        self.pending = still_pending;
        ready
    }

    /// Retires a view incarnation, discarding any undelivered commands regardless of replay policy (E4).
    pub fn retire_incarnation(&mut self, target: ViewIncarnation) -> Vec<DiscardedViewCommand> {
        self.retired.insert(target);
        let mut newly_discarded = Vec::new();
        let mut keep = Vec::new();
        for cmd in self.pending.drain(..) {
            if cmd.target == target {
                let rec = DiscardedViewCommand {
                    command_seq: cmd.command_seq,
                    target: cmd.target,
                    command_name: cmd.command_name,
                    reason: "incarnation retired before mount acknowledgement".into(),
                };
                self.discarded.push(rec.clone());
                newly_discarded.push(rec);
            } else {
                keep.push(cmd);
            }
        }
        self.pending = keep;
        newly_discarded
    }

    /// Plan reload (LLP 1172.005 E11): discards all undelivered commands regardless of replay policy.
    pub fn on_plan_reload(&mut self) -> Vec<DiscardedViewCommand> {
        let mut newly_discarded = Vec::new();
        for cmd in self.pending.drain(..) {
            let rec = DiscardedViewCommand {
                command_seq: cmd.command_seq,
                target: cmd.target,
                command_name: cmd.command_name,
                reason: "plan reloaded before delivery".into(),
            };
            self.discarded.push(rec.clone());
            newly_discarded.push(rec);
        }
        newly_discarded
    }

    /// Rebuilds the replay command list for journal rebuild or checkpoint restore (E4):
    /// - `Once`: NEVER replayed;
    /// - `ReplaySafe`: replayed in recorded order;
    /// - `CoalesceLatest`: only the latest command per `(target, command_name)` is replayed.
    pub fn replay_for_restore(&self, target: ViewIncarnation) -> Vec<ViewCommandIntent> {
        let mut latest_coalesce: BTreeMap<&str, u64> = BTreeMap::new();
        for cmd in &self.journal {
            if cmd.target == target && cmd.replay == ViewReplayPolicy::CoalesceLatest {
                latest_coalesce.insert(cmd.command_name.as_str(), cmd.command_seq);
            }
        }
        self.journal
            .iter()
            .filter(|cmd| {
                if cmd.target != target {
                    return false;
                }
                match cmd.replay {
                    ViewReplayPolicy::Once => false,
                    ViewReplayPolicy::ReplaySafe => true,
                    ViewReplayPolicy::CoalesceLatest => {
                        latest_coalesce.get(cmd.command_name.as_str()) == Some(&cmd.command_seq)
                    }
                }
            })
            .cloned()
            .collect()
    }

    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }

    pub fn discarded(&self) -> &[DiscardedViewCommand] {
        &self.discarded
    }
}

/// Turn-snapshotted published values read synchronously by the engine and `measure()`
/// without acquiring any reservation or executing module code (LLP 1172.008 E2).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PublishedSnapshots {
    staged: BTreeMap<(String, String), Json>,
    frozen: BTreeMap<(String, String), Json>,
}

impl PublishedSnapshots {
    pub fn publish(&mut self, package_id: impl Into<String>, name: impl Into<String>, value: Json) {
        self.staged.insert((package_id.into(), name.into()), value);
    }

    /// Freezes staged publishes as a consistent per-turn snapshot.
    pub fn freeze_turn(&mut self) {
        for (k, v) in std::mem::take(&mut self.staged) {
            self.frozen.insert(k, v);
        }
    }

    /// Synchronous read used by engine turns and `measure(maxWidth, maxHeight)` (zero locks/leases).
    pub fn read(&self, package_id: &str, name: &str) -> Option<&Json> {
        self.frozen.get(&(package_id.to_string(), name.to_string()))
    }

    pub fn snapshot_map(&self) -> &BTreeMap<(String, String), Json> {
        &self.frozen
    }
}
