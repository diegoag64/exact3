//! `@exact/clipboard`: W3C Async Clipboard schema, the shared Rust PNG/APNG and HTML
//! sanitizer link unit, and TTL temp-file cleanup (LLP 1172.008.000 §3.7, LLP 1172.008 E3).
#![deny(unsafe_code)]

pub mod ffi;
pub mod native;
mod sanitize;

#[cfg(test)]
mod native_tests;
#[cfg(test)]
mod tests;

pub use sanitize::{
    crc32_ieee, sanitize_html, sanitize_png, SanitizeError, ALLOWED_PNG_CHUNKS, ALLOWED_TAGS,
    DROP_BODY_TAGS, MAX_CLIPBOARD_BYTES, MAX_DEPTH,
};

use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde_json::{json, Value as Json};
use std::collections::BTreeMap;
use std::path::PathBuf;

pub const PACKAGE_ID: &str = "@exact/clipboard";

/// Manages clipboard spill temp files cleaned on TTL expiry and `destroy()` (LLP 1172.008.000 §3.7).
#[derive(Default)]
pub struct ClipboardTempTracker {
    entries: BTreeMap<PathBuf, u64>,
}

impl ClipboardTempTracker {
    pub fn track(&mut self, path: PathBuf, expires_at_ms: u64) {
        self.entries.insert(path, expires_at_ms);
    }

    pub fn sweep_expired(&mut self, now_ms: u64) -> usize {
        let expired: Vec<PathBuf> = self
            .entries
            .iter()
            .filter(|(_, &exp)| exp <= now_ms)
            .map(|(p, _)| p.clone())
            .collect();
        for p in &expired {
            self.entries.remove(p);
            let _ = std::fs::remove_file(p);
        }
        expired.len()
    }

    /// Stops tracking `path` and unlinks it; false when it was not tracked.
    pub fn discard(&mut self, path: &std::path::Path) -> bool {
        let tracked = self.entries.remove(path).is_some();
        if tracked {
            let _ = std::fs::remove_file(path);
        }
        tracked
    }

    pub fn paths(&self) -> Vec<PathBuf> {
        self.entries.keys().cloned().collect()
    }

    pub fn destroy(&mut self) -> usize {
        let all = std::mem::take(&mut self.entries);
        let n = all.len();
        for (p, _) in all {
            let _ = std::fs::remove_file(p);
        }
        n
    }
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "W3C Async Clipboard with shared Rust HTML and PNG/APNG sanitization.".into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![ShapeDecl {
            name: "ClipboardText".into(),
            fields: vec![FieldDecl {
                name: "text".into(),
                ty: TypeRef::Option {
                    inner: Box::new(TypeRef::String { max_bytes: None }),
                },
                optional: false,
                doc: "Plain text read from the clipboard, or none when empty.".into(),
            }],
            doc: "Result record for reading plain text from the clipboard.".into(),
        }],
        enums: vec![],
        slices: vec![SliceDecl {
            name: "core".into(),
            link_unit: "exact_clipboard_core".into(),
            shared_rust_core: Some("exact_pkg_clipboard".into()),
            host_services: vec![],
            grants: vec![],
            contributions: vec![],
            required_config_keys: vec![],
            doc: "Text, sanitized HTML, and sanitized PNG/APNG clipboard read/write.".into(),
        }],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: vec![
                Target::Ios,
                Target::Macos,
                Target::Android,
                Target::Web,
                Target::Linux,
                Target::Windows,
            ],
            targets: Target::ALL
                .into_iter()
                .map(|t| {
                    let supported = t != Target::Tvos;
                    TargetSupport {
                        target: t,
                        supported,
                        min_os: None,
                        refusal_reason: (!supported)
                            .then(|| "tvOS has no system pasteboard".into()),
                        binding: supported.then(|| format!("clipboard_{}", t.as_str())),
                        predicates: vec![],
                        receipt_class: ReceiptClass::Unattended,
                    }
                })
                .collect(),
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![
            OperationDecl {
                name: "readText".into(),
                slice: "core".into(),
                affinity: ExecutionAffinity::Pool,
                sync_from_owner: false,
                args: vec![],
                result: TypeRef::Named {
                    name: "ClipboardText".into(),
                },
                errors: vec!["PERMISSION_DENIED".into()],
                resources: vec![ResourceKey::new(PACKAGE_ID, "pasteboard")],
                coordinators: vec![],
                contention: ContentionPolicy::Queue,
                retain_lease_across_callbacks: false,
                callbacks: vec![],
                durable: None,
                grants: vec![GrantSpec::Capability {
                    name: "clipboard.read".into(),
                }],
                requires_user_activation: true,
                requires_foreground: true,
                doc: "Read plain text from clipboard.".into(),
            },
            OperationDecl {
                name: "writeText".into(),
                slice: "core".into(),
                affinity: ExecutionAffinity::Pool,
                sync_from_owner: false,
                args: vec![FieldDecl {
                    name: "text".into(),
                    ty: TypeRef::String { max_bytes: None },
                    optional: false,
                    doc: "UTF-8 text.".into(),
                }],
                result: TypeRef::Unit,
                errors: vec!["PAYLOAD_TOO_LARGE".into()],
                resources: vec![ResourceKey::new(PACKAGE_ID, "pasteboard")],
                coordinators: vec![],
                contention: ContentionPolicy::Queue,
                retain_lease_across_callbacks: false,
                callbacks: vec![],
                durable: None,
                grants: vec![GrantSpec::Capability {
                    name: "clipboard.write".into(),
                }],
                requires_user_activation: false,
                requires_foreground: true,
                doc: "Write plain text to clipboard.".into(),
            },
            OperationDecl {
                name: "writeHtml".into(),
                slice: "core".into(),
                affinity: ExecutionAffinity::Pool,
                sync_from_owner: false,
                args: vec![FieldDecl {
                    name: "html".into(),
                    ty: TypeRef::String { max_bytes: None },
                    optional: false,
                    doc: "HTML markup sanitized before writing.".into(),
                }],
                result: TypeRef::String { max_bytes: None },
                errors: vec!["PAYLOAD_TOO_LARGE".into()],
                resources: vec![ResourceKey::new(PACKAGE_ID, "pasteboard")],
                coordinators: vec![],
                contention: ContentionPolicy::Queue,
                retain_lease_across_callbacks: false,
                callbacks: vec![],
                durable: None,
                grants: vec![GrantSpec::Capability {
                    name: "clipboard.write".into(),
                }],
                requires_user_activation: false,
                requires_foreground: true,
                doc: "Sanitize and write HTML to clipboard.".into(),
            },
            OperationDecl {
                name: "writePng".into(),
                slice: "core".into(),
                affinity: ExecutionAffinity::Pool,
                sync_from_owner: false,
                args: vec![FieldDecl {
                    name: "png".into(),
                    ty: TypeRef::Bytes {
                        max_bytes: Some(MAX_CLIPBOARD_BYTES as u32),
                    },
                    optional: false,
                    doc: "PNG or APNG bytes sanitized before writing.".into(),
                }],
                result: TypeRef::Unit,
                errors: vec![
                    "PAYLOAD_TOO_LARGE".into(),
                    "INVALID_PNG".into(),
                    "SPILL_FAILED".into(),
                ],
                resources: vec![ResourceKey::new(PACKAGE_ID, "pasteboard")],
                coordinators: vec![],
                contention: ContentionPolicy::Queue,
                retain_lease_across_callbacks: false,
                callbacks: vec![],
                durable: None,
                grants: vec![GrantSpec::Capability {
                    name: "clipboard.write".into(),
                }],
                requires_user_activation: false,
                requires_foreground: true,
                doc: "Sanitize a PNG/APNG and write it to clipboard.".into(),
            },
        ],
        published_values: vec![],
        streams: vec![],
        views: vec![],
        activation_roots: vec![],
    }
}

/// Pure package-owned L1 reducer for `@exact/clipboard` (`Binding::Double`, E12).
pub struct ClipboardReducer;

impl L1Reducer for ClipboardReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: json!({"text": null, "html": null}),
            durable: json!({}),
        }
    }

    fn step(
        &self,
        state: &ReducerState,
        input: &ReducerInput,
        _env: &StepEnv,
    ) -> (ReducerState, Vec<ReducerEffect>) {
        let mut next = state.clone();
        let mut effects = Vec::new();
        if let ReducerInput::Call {
            request_id,
            operation,
            args,
        } = input
        {
            match operation.as_str() {
                "writeText" => {
                    let t = args.get("text").and_then(Json::as_str).unwrap_or("");
                    next.session["text"] = json!(t);
                    effects.push(ReducerEffect::Reply {
                        request_id: *request_id,
                        result: Ok(Json::Null),
                    });
                }
                "readText" => {
                    let val = next.session["text"].clone();
                    effects.push(ReducerEffect::Reply {
                        request_id: *request_id,
                        result: Ok(json!({ "text": val })),
                    });
                }
                "writeHtml" => {
                    let raw = args.get("html").and_then(Json::as_str).unwrap_or("");
                    match sanitize_html(raw) {
                        Ok(clean) => {
                            next.session["html"] = json!(clean.clone());
                            effects.push(ReducerEffect::Reply {
                                request_id: *request_id,
                                result: Ok(json!(clean)),
                            });
                        }
                        Err(_) => {
                            effects.push(ReducerEffect::Reply {
                                request_id: *request_id,
                                result: Err("PAYLOAD_TOO_LARGE".into()),
                            });
                        }
                    }
                }
                "writePng" => {
                    let bytes: Option<Vec<u8>> =
                        args.get("png").and_then(Json::as_array).and_then(|a| {
                            a.iter()
                                .map(|v| v.as_u64().and_then(|n| u8::try_from(n).ok()))
                                .collect()
                        });
                    let result = match bytes.as_deref().map(sanitize_png) {
                        Some(Ok(_)) => Ok(Json::Null),
                        Some(Err(SanitizeError::PayloadTooLarge { .. })) => {
                            Err("PAYLOAD_TOO_LARGE".into())
                        }
                        _ => Err("INVALID_PNG".into()),
                    };
                    effects.push(ReducerEffect::Reply {
                        request_id: *request_id,
                        result,
                    });
                }
                _ => {}
            }
        }
        (next, effects)
    }
}
