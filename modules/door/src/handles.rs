//! Runtime-held, reference-counted, generation-stamped native object handles with
//! strict cross-provider and cross-binding validation (LLP 1172.008 E9, E12).

use crate::{Binding, DoorError};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct HandleId(pub u64);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedHandleRecord {
    pub id: HandleId,
    pub kind: String,
    pub package_id: String,
    pub provider: String,
    pub binding: Binding,
    pub session_id: u64,
    pub generation: u64,
    pub ref_count: u32,
}

#[derive(Clone, Debug, Default)]
pub struct HandleTable {
    next_id: u64,
    handles: BTreeMap<HandleId, SharedHandleRecord>,
    released_order: Vec<HandleId>,
}

impl HandleTable {
    pub fn allocate(
        &mut self,
        kind: impl Into<String>,
        package_id: impl Into<String>,
        provider: impl Into<String>,
        binding: Binding,
        session_id: u64,
        generation: u64,
    ) -> HandleId {
        self.next_id += 1;
        let id = HandleId(self.next_id);
        self.handles.insert(
            id,
            SharedHandleRecord {
                id,
                kind: kind.into(),
                package_id: package_id.into(),
                provider: provider.into(),
                binding,
                session_id,
                generation,
                ref_count: 1,
            },
        );
        id
    }

    pub fn retain(
        &mut self,
        id: HandleId,
        session_id: u64,
        generation: u64,
    ) -> Result<u32, DoorError> {
        let rec = self.handles.get_mut(&id).ok_or(DoorError::HandleMismatch {
            reason: format!("unknown or released handle {}", id.0),
        })?;
        if rec.session_id != session_id || rec.generation != generation {
            return Err(DoorError::HandleMismatch {
                reason: format!(
                    "handle {} belongs to a different session or generation",
                    id.0
                ),
            });
        }
        rec.ref_count += 1;
        Ok(rec.ref_count)
    }

    /// Validates that a handle entering a consumer matches the consumer's session, generation,
    /// kind, and binding compatibility (a `Double`/`Fixture` handle cannot enter a `Real` consumer
    /// without an explicit bridge, LLP 1172.008 E12).
    pub fn validate_for_consumer(
        &self,
        id: HandleId,
        expected_kind: &str,
        consumer_session: u64,
        consumer_generation: u64,
        consumer_binding: Binding,
        explicit_bridge: bool,
    ) -> Result<&SharedHandleRecord, DoorError> {
        let rec = self.handles.get(&id).ok_or(DoorError::HandleMismatch {
            reason: format!("handle {} does not exist or was released", id.0),
        })?;
        if rec.session_id != consumer_session || rec.generation != consumer_generation {
            return Err(DoorError::HandleMismatch {
                reason: format!(
                    "handle {} is stale for session {consumer_session} gen {consumer_generation}",
                    id.0
                ),
            });
        }
        if rec.kind != expected_kind {
            return Err(DoorError::HandleMismatch {
                reason: format!(
                    "handle {} has kind {:?}, expected {:?}",
                    id.0, rec.kind, expected_kind
                ),
            });
        }
        if consumer_binding == Binding::Real && rec.binding != Binding::Real && !explicit_bridge {
            return Err(DoorError::HandleMismatch {
                reason: format!(
                    "non-real ({:?}) handle {} cannot enter a bound real consumer without an explicit bridge (LLP 1172.008 E12)",
                    rec.binding, id.0
                ),
            });
        }
        Ok(rec)
    }

    /// Decrements reference count; when zero, removes handle and records ordered release.
    pub fn release(&mut self, id: HandleId) -> bool {
        let remove = match self.handles.get_mut(&id) {
            Some(rec) if rec.ref_count > 1 => {
                rec.ref_count -= 1;
                false
            }
            Some(_) => true,
            None => return false,
        };
        if remove {
            self.handles.remove(&id);
            self.released_order.push(id);
            true
        } else {
            false
        }
    }

    pub fn destroy_session(&mut self, session_id: u64) -> Vec<HandleId> {
        let doomed: Vec<HandleId> = self
            .handles
            .values()
            .filter(|h| h.session_id == session_id)
            .map(|h| h.id)
            .collect();
        for id in &doomed {
            self.handles.remove(id);
            self.released_order.push(*id);
        }
        doomed
    }

    pub fn active_count(&self) -> usize {
        self.handles.len()
    }

    pub fn released_order(&self) -> &[HandleId] {
        &self.released_order
    }
}
