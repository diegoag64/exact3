//! `@exact/convex`: Tier-2 maintained Convex backend sync protocol client built strictly
//! above standard network/stream/Contract seams (LLP 1172.008.000 §1.1,
//! `1172.008.000/tier2-isolation`).
//!
//! Adds ZERO bytes when unused, ZERO core-runtime symbols, ZERO native OS bindings,
//! and ZERO native permissions/bundle contributions when used.
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use std::collections::BTreeMap;

pub const PACKAGE_ID: &str = "@exact/convex";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuerySubscription {
    pub query_id: u64,
    pub udf_path: String,
    pub args: Json,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SyncMessage {
    ModifyQuerySet {
        base_version: u64,
        new_version: u64,
        added: Vec<QuerySubscription>,
        removed: Vec<u64>,
    },
    Mutation {
        request_id: u64,
        udf_path: String,
        args: Json,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConvexError {
    InvalidDeploymentUrl(String),
    EmptyUdfPath,
}

/// Validates a Convex deployment URL (`https://...`) without requiring any native grant.
pub fn validate_deployment_url(url: &str) -> Result<(), ConvexError> {
    let lc = url.to_ascii_lowercase();
    if !(lc.starts_with("https://") || lc.starts_with("http://127.0.0.1:")) {
        return Err(ConvexError::InvalidDeploymentUrl(url.into()));
    }
    Ok(())
}

/// Pure deterministic Convex query-set and optimistic-mutation state machine (zero native I/O).
pub struct ConvexSyncClient {
    deployment_url: String,
    query_set_version: u64,
    next_query_id: u64,
    next_request_id: u64,
    active_queries: BTreeMap<u64, QuerySubscription>,
    cached_results: BTreeMap<u64, Json>,
}

impl ConvexSyncClient {
    pub fn new(deployment_url: &str) -> Result<Self, ConvexError> {
        validate_deployment_url(deployment_url)?;
        Ok(Self {
            deployment_url: deployment_url.into(),
            query_set_version: 0,
            next_query_id: 0,
            next_request_id: 0,
            active_queries: BTreeMap::new(),
            cached_results: BTreeMap::new(),
        })
    }

    pub fn deployment_url(&self) -> &str {
        &self.deployment_url
    }

    pub fn subscribe(
        &mut self,
        udf_path: &str,
        args: Json,
    ) -> Result<(u64, SyncMessage), ConvexError> {
        if udf_path.trim().is_empty() || !udf_path.contains(':') {
            return Err(ConvexError::EmptyUdfPath);
        }
        self.next_query_id += 1;
        let query_id = self.next_query_id;
        let sub = QuerySubscription {
            query_id,
            udf_path: udf_path.into(),
            args,
        };
        self.active_queries.insert(query_id, sub.clone());
        let base_version = self.query_set_version;
        self.query_set_version += 1;
        Ok((
            query_id,
            SyncMessage::ModifyQuerySet {
                base_version,
                new_version: self.query_set_version,
                added: vec![sub],
                removed: vec![],
            },
        ))
    }

    pub fn apply_transition(&mut self, updates: Vec<(u64, Json)>) {
        for (qid, val) in updates {
            if self.active_queries.contains_key(&qid) {
                self.cached_results.insert(qid, val);
            }
        }
    }

    pub fn query_value(&self, query_id: u64) -> Option<&Json> {
        self.cached_results.get(&query_id)
    }

    pub fn enqueue_mutation(
        &mut self,
        udf_path: &str,
        args: Json,
    ) -> Result<SyncMessage, ConvexError> {
        if udf_path.trim().is_empty() || !udf_path.contains(':') {
            return Err(ConvexError::EmptyUdfPath);
        }
        self.next_request_id += 1;
        Ok(SyncMessage::Mutation {
            request_id: self.next_request_id,
            udf_path: udf_path.into(),
            args,
        })
    }
}

/// Tier-2 schema verifying zero native permissions, zero bundle contributions, and zero
/// core-runtime host services (`1172.008.000/tier2-isolation`).
pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "Tier-2 Convex reactive sync protocol layered above standard network seams.".into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![],
        enums: vec![],
        slices: vec![SliceDecl {
            name: "client".into(),
            link_unit: "exact_pkg_convex_client".into(),
            shared_rust_core: Some("exact-pkg-convex".into()),
            host_services: vec![],
            grants: vec![],
            contributions: vec![],
            required_config_keys: vec![],
            doc: "Pure reactive query/mutation sync client with zero native OS permissions.".into(),
        }],
        providers: vec![ProviderDecl {
            name: "portable".into(),
            default_for_targets: Target::ALL.to_vec(),
            targets: Target::ALL
                .iter()
                .map(|&target| TargetSupport {
                    target,
                    supported: true,
                    min_os: None,
                    refusal_reason: None,
                    binding: Some("PortableConvexProtocol".into()),
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                })
                .collect(),
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![OperationDecl {
            name: "syncStatus".into(),
            slice: "client".into(),
            affinity: ExecutionAffinity::Pool,
            sync_from_owner: false,
            args: vec![],
            result: TypeRef::String {
                max_bytes: Some(64),
            },
            errors: vec![],
            resources: vec![],
            coordinators: vec![],
            contention: ContentionPolicy::Queue,
            retain_lease_across_callbacks: false,
            callbacks: vec![],
            durable: None,
            grants: vec![],
            requires_user_activation: false,
            requires_foreground: false,
            doc: "Return current Convex sync connection state.".into(),
        }],
        published_values: vec![],
        streams: vec![],
        views: vec![],
        activation_roots: vec![],
    }
}
