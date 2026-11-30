//! `@exact/translation`: On-device translation with BCP-47 canonicalization, Android
//! `ACCESS_NETWORK_STATE`, `cancel()`, Apple download task cleanup on `destroy()`, and
//! Web `AbortSignal` support (LLP 1172.008.000 §3.7).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde_json::json;
use std::collections::BTreeSet;

pub const PACKAGE_ID: &str = "@exact/translation";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TranslationError {
    Destroyed,
    InvalidLanguageTag(String),
    SameSourceAndTarget(String),
    Cancelled,
}

/// Canonicalizes a BCP-47 tag (`en_us` -> `en-US`, `zh_hant_tw` -> `zh-Hant-TW`).
pub fn canonicalize_bcp47(raw: &str) -> Result<String, TranslationError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 35 {
        return Err(TranslationError::InvalidLanguageTag(raw.into()));
    }
    let normalized = trimmed.replace('_', "-");
    let parts: Vec<&str> = normalized.split('-').collect();
    if parts.is_empty()
        || parts
            .iter()
            .any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_alphanumeric()))
    {
        return Err(TranslationError::InvalidLanguageTag(raw.into()));
    }
    let primary = parts[0].to_ascii_lowercase();
    if !(2..=3).contains(&primary.len()) || !primary.bytes().all(|b| b.is_ascii_alphabetic()) {
        return Err(TranslationError::InvalidLanguageTag(raw.into()));
    }
    let mut out = vec![primary];
    for sub in &parts[1..] {
        if sub.len() == 4 && sub.bytes().all(|b| b.is_ascii_alphabetic()) {
            let mut chars = sub.chars();
            let first = chars.next().unwrap().to_ascii_uppercase();
            let rest: String = chars.map(|c| c.to_ascii_lowercase()).collect();
            out.push(format!("{first}{rest}"));
        } else if sub.len() == 2 && sub.bytes().all(|b| b.is_ascii_alphabetic()) {
            out.push(sub.to_ascii_uppercase());
        } else {
            out.push(sub.to_ascii_lowercase());
        }
    }
    Ok(out.join("-"))
}

/// Tracks active model downloads and translation tasks so `cancel()` and `destroy()`
/// clean up Apple/Android/Web download handles cleanly.
#[derive(Default)]
pub struct TranslationSession {
    destroyed: bool,
    active_downloads: BTreeSet<u64>,
}

impl TranslationSession {
    pub fn begin_download(
        &mut self,
        task_id: u64,
        source: &str,
        target: &str,
    ) -> Result<(String, String), TranslationError> {
        if self.destroyed {
            return Err(TranslationError::Destroyed);
        }
        let src = canonicalize_bcp47(source)?;
        let dst = canonicalize_bcp47(target)?;
        if src == dst {
            return Err(TranslationError::SameSourceAndTarget(src));
        }
        self.active_downloads.insert(task_id);
        Ok((src, dst))
    }

    pub fn cancel(&mut self, task_id: u64) -> bool {
        self.active_downloads.remove(&task_id)
    }

    pub fn active_download_count(&self) -> usize {
        self.active_downloads.len()
    }

    pub fn destroy(&mut self) {
        self.destroyed = true;
        self.active_downloads.clear();
    }
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "On-device text translation with BCP-47 canonicalization and cancellable downloads."
            .into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![],
        enums: vec![],
        slices: vec![SliceDecl {
            name: "core".into(),
            link_unit: "exact_pkg_translation_core".into(),
            shared_rust_core: Some("exact-pkg-translation".into()),
            host_services: vec![],
            grants: vec![],
            contributions: vec![BundleContribution::AndroidPermission {
                name: "android.permission.ACCESS_NETWORK_STATE".into(),
            }],
            required_config_keys: vec![],
            doc: "On-device translation and language pack downloads.".into(),
        }],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: vec![Target::Ios, Target::Macos, Target::Android, Target::Web],
            targets: vec![
                supported(Target::Ios, "AppleTranslationFramework"),
                supported(Target::Macos, "AppleTranslationFramework"),
                supported(Target::Android, "AndroidMlKitTranslate"),
                supported(Target::Web, "WebTranslatorApi"),
                refused(
                    Target::Tvos,
                    "Translation framework is unavailable on tvOS.",
                ),
                refused(Target::Linux, "No OS-bundled translation engine on Linux."),
                refused(
                    Target::Windows,
                    "No OS-bundled translation engine on Windows.",
                ),
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![OperationDecl {
            name: "translate".into(),
            slice: "core".into(),
            affinity: ExecutionAffinity::Pool,
            sync_from_owner: false,
            args: vec![
                FieldDecl {
                    name: "text".into(),
                    ty: TypeRef::String {
                        max_bytes: Some(32768),
                    },
                    optional: false,
                    doc: "Source text.".into(),
                },
                FieldDecl {
                    name: "source".into(),
                    ty: TypeRef::String {
                        max_bytes: Some(35),
                    },
                    optional: false,
                    doc: "Source BCP-47 language tag.".into(),
                },
                FieldDecl {
                    name: "target".into(),
                    ty: TypeRef::String {
                        max_bytes: Some(35),
                    },
                    optional: false,
                    doc: "Target BCP-47 language tag.".into(),
                },
            ],
            result: TypeRef::String {
                max_bytes: Some(65536),
            },
            errors: vec!["InvalidLanguageTag".into(), "Cancelled".into()],
            resources: vec![],
            coordinators: vec![],
            contention: ContentionPolicy::Queue,
            retain_lease_across_callbacks: false,
            callbacks: vec![],
            durable: None,
            grants: vec![],
            requires_user_activation: false,
            requires_foreground: false,
            doc: "Translate text between canonical BCP-47 languages.".into(),
        }],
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

fn refused(target: Target, reason: &str) -> TargetSupport {
    TargetSupport {
        target,
        supported: false,
        min_os: None,
        refusal_reason: Some(reason.into()),
        binding: None,
        predicates: vec![],
        receipt_class: ReceiptClass::Unattended,
    }
}

#[derive(Clone, Default)]
pub struct TranslationReducer;

impl L1Reducer for TranslationReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: json!({}),
            durable: json!({}),
        }
    }

    fn step(
        &self,
        state: &ReducerState,
        input: &ReducerInput,
        _env: &StepEnv,
    ) -> (ReducerState, Vec<ReducerEffect>) {
        let next = state.clone();
        if let ReducerInput::Call {
            request_id,
            operation,
            args,
        } = input
        {
            if operation == "translate" {
                let text = args.get("text").and_then(|v| v.as_str()).unwrap_or("");
                let dst = args.get("target").and_then(|v| v.as_str()).unwrap_or("en");
                return (
                    next,
                    vec![ReducerEffect::Reply {
                        request_id: *request_id,
                        result: Ok(json!(format!("[{dst}] {text}"))),
                    }],
                );
            }
        }
        (next, vec![])
    }
}
