//! `@exact/search-index`: CoreSpotlight, Android AppSearch, and SQLite FTS5 mirror
//! full-text document indexing and prefix query engine (LLP 1172.008.000 §2, §3.7).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};
use std::collections::{BTreeMap, BTreeSet};

pub const PACKAGE_ID: &str = "@exact/search-index";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchDocument {
    pub id: String,
    pub title: String,
    pub body: String,
    pub keywords: Vec<String>,
    pub route: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchHit {
    pub id: String,
    pub title: String,
    pub route: String,
    pub score: u32,
}

/// Tokenizes text into normalized lowercase ASCII/Unicode alphanumeric terms.
pub fn tokenize(text: &str) -> Vec<String> {
    let mut terms = Vec::new();
    let mut cur = String::new();
    for ch in text.chars() {
        if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                cur.push(lc);
            }
        } else if !cur.is_empty() {
            terms.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        terms.push(cur);
    }
    terms
}

/// Pure-Rust in-process search mirror matching CoreSpotlight / AppSearch / SQLite FTS5 ranking.
#[derive(Clone, Debug, Default)]
pub struct SearchMirror {
    docs: BTreeMap<String, SearchDocument>,
    inverted: BTreeMap<String, BTreeSet<String>>,
}

impl SearchMirror {
    pub fn upsert(&mut self, doc: SearchDocument) -> Result<(), String> {
        if doc.id.trim().is_empty() {
            return Err("document id must not be empty".into());
        }
        if !doc.route.starts_with('/') {
            return Err("document route must start with '/'".into());
        }
        self.remove(&doc.id);
        let mut terms = BTreeSet::new();
        for t in tokenize(&doc.title)
            .into_iter()
            .chain(tokenize(&doc.body))
            .chain(doc.keywords.iter().flat_map(|k| tokenize(k)))
        {
            terms.insert(t);
        }
        for term in terms {
            self.inverted
                .entry(term)
                .or_default()
                .insert(doc.id.clone());
        }
        self.docs.insert(doc.id.clone(), doc);
        Ok(())
    }

    pub fn remove(&mut self, id: &str) -> bool {
        if self.docs.remove(id).is_none() {
            return false;
        }
        self.inverted.retain(|_, ids| {
            ids.remove(id);
            !ids.is_empty()
        });
        true
    }

    pub fn clear(&mut self) {
        self.docs.clear();
        self.inverted.clear();
    }

    /// Executes an AND-prefix search returning hits ranked by title weight + body matches.
    pub fn query(&self, raw_query: &str, limit: usize) -> Vec<SearchHit> {
        let q_terms = tokenize(raw_query);
        if q_terms.is_empty() || limit == 0 {
            return Vec::new();
        }
        let mut candidate_ids: Option<BTreeSet<String>> = None;
        for q in &q_terms {
            let mut matches = BTreeSet::new();
            for (term, ids) in self.inverted.range(q.clone()..) {
                if !term.starts_with(q.as_str()) {
                    break;
                }
                matches.extend(ids.iter().cloned());
            }
            candidate_ids = Some(match candidate_ids {
                None => matches,
                Some(prev) => prev.intersection(&matches).cloned().collect(),
            });
        }
        let mut hits: Vec<SearchHit> = candidate_ids
            .unwrap_or_default()
            .into_iter()
            .filter_map(|id| self.docs.get(&id))
            .map(|doc| {
                let title_tokens = tokenize(&doc.title);
                let mut score = 1u32;
                for q in &q_terms {
                    if title_tokens.iter().any(|t| t == q) {
                        score += 10;
                    } else if title_tokens.iter().any(|t| t.starts_with(q.as_str())) {
                        score += 5;
                    }
                }
                SearchHit {
                    id: doc.id.clone(),
                    title: doc.title.clone(),
                    route: doc.route.clone(),
                    score,
                }
            })
            .collect();
        hits.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.id.cmp(&b.id)));
        hits.truncate(limit);
        hits
    }

    pub fn destroy(&mut self) {
        self.clear();
    }
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "OS search indexing (CoreSpotlight, AppSearch) and local SQLite FTS5 mirror.".into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![],
        enums: vec![],
        slices: vec![SliceDecl {
            name: "index".into(),
            link_unit: "exact_pkg_search_index_core".into(),
            shared_rust_core: Some("exact-pkg-search-index".into()),
            host_services: vec![],
            grants: vec![],
            contributions: vec![],
            required_config_keys: vec![],
            doc: "Document indexing and full-text search queries.".into(),
        }],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: Target::ALL.to_vec(),
            targets: vec![
                supported(Target::Ios, "CoreSpotlightIndex"),
                supported(Target::Macos, "CoreSpotlightIndex"),
                supported(Target::Tvos, "SqliteFts5SearchIndex"),
                supported(Target::Android, "AndroidAppSearchIndex"),
                supported(Target::Web, "WebMirrorSearchIndex"),
                supported(Target::Linux, "SqliteFts5SearchIndex"),
                supported(Target::Windows, "SqliteFts5SearchIndex"),
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![
            op(
                "indexDocuments",
                TypeRef::Unit,
                "Upsert searchable documents.",
            ),
            op(
                "removeDocuments",
                TypeRef::Unit,
                "Remove indexed documents by id.",
            ),
            op(
                "search",
                TypeRef::String { max_bytes: None },
                "Query indexed documents.",
            ),
        ],
        published_values: vec![],
        streams: vec![],
        views: vec![],
        activation_roots: vec![],
    }
}

fn supported(target: Target, binding: &str) -> TargetSupport {
    TargetSupport {
        target,
        supported: true,
        min_os: None,
        refusal_reason: None,
        binding: Some(binding.into()),
        predicates: vec![],
        receipt_class: ReceiptClass::Unattended,
    }
}

fn op(name: &str, result: TypeRef, doc: &str) -> OperationDecl {
    OperationDecl {
        name: name.into(),
        slice: "index".into(),
        affinity: ExecutionAffinity::Pool,
        sync_from_owner: false,
        args: vec![],
        result,
        errors: vec!["InvalidDocument".into()],
        resources: vec![],
        coordinators: vec![],
        contention: ContentionPolicy::Queue,
        retain_lease_across_callbacks: false,
        callbacks: vec![],
        durable: None,
        grants: vec![],
        requires_user_activation: false,
        requires_foreground: false,
        doc: doc.into(),
    }
}

#[derive(Default)]
pub struct SearchIndexReducer;

impl L1Reducer for SearchIndexReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: Json::Null,
            durable: json!({ "ids": [] }),
        }
    }

    fn step(
        &self,
        state: &ReducerState,
        input: &ReducerInput,
        _env: &StepEnv,
    ) -> (ReducerState, Vec<ReducerEffect>) {
        let mut next = state.clone();
        if let ReducerInput::Call {
            request_id,
            operation,
            args,
        } = input
        {
            match operation.as_str() {
                "indexDocuments" => {
                    if let Some(id) = args.get("id").and_then(Json::as_str) {
                        if let Some(arr) = next.durable["ids"].as_array_mut() {
                            if !arr.iter().any(|v| v.as_str() == Some(id)) {
                                arr.push(json!(id));
                            }
                        }
                    }
                    return (
                        next,
                        vec![ReducerEffect::Reply {
                            request_id: *request_id,
                            result: Ok(Json::Null),
                        }],
                    );
                }
                "search" => {
                    return (
                        next,
                        vec![ReducerEffect::Reply {
                            request_id: *request_id,
                            result: Ok(state.durable["ids"].clone()),
                        }],
                    );
                }
                _ => {}
            }
        }
        (next, vec![])
    }
}
