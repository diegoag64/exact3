//! `@exact/clipboard`: W3C Async Clipboard schema + shared Rust PNG/APNG and HTML
//! sanitizer link unit + TTL temp-file cleanup (LLP 1172.008.000 §3.7, LLP 1172.008 E3).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde_json::{json, Value as Json};
use std::collections::BTreeMap;
use std::path::PathBuf;

pub const PACKAGE_ID: &str = "@exact/clipboard";
/// Clipboard payload ceiling (64 MiB, matching LLP 1172.008.000 §3.7).
pub const MAX_CLIPBOARD_BYTES: usize = 64 * 1024 * 1024;
const PNG_SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

/// Allowed PNG & APNG chunks kept by the sanitizer; ancillary text/metadata chunks
/// (`tEXt`, `zTXt`, `iTXt`, `eXIf`) are stripped cleanly.
const ALLOWED_PNG_CHUNKS: &[[u8; 4]] = &[
    *b"IHDR", *b"PLTE", *b"IDAT", *b"IEND", *b"tRNS", *b"acTL", *b"fcTL", *b"fdAT", *b"sRGB",
    *b"gAMA", *b"pHYs", *b"cHRM",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SanitizeError {
    PayloadTooLarge { bytes: usize, max: usize },
    InvalidPngSignature,
    TruncatedChunk,
    BadChunkCrc { chunk_type: [u8; 4] },
    MissingCriticalChunk(&'static str),
}

/// Validates and sanitizes a PNG/APNG payload in pure Rust (single cross-platform implementation, E3):
/// verifies PNG signature, enforces 64 MiB cap, validates every chunk's IEEE CRC-32, strips
/// untrusted metadata chunks, and preserves APNG animation chunks (`acTL`/`fcTL`/`fdAT`).
pub fn sanitize_png(bytes: &[u8]) -> Result<Vec<u8>, SanitizeError> {
    if bytes.len() > MAX_CLIPBOARD_BYTES {
        return Err(SanitizeError::PayloadTooLarge {
            bytes: bytes.len(),
            max: MAX_CLIPBOARD_BYTES,
        });
    }
    if bytes.len() < 8 || &bytes[..8] != PNG_SIGNATURE {
        return Err(SanitizeError::InvalidPngSignature);
    }
    let mut out = Vec::with_capacity(bytes.len());
    out.extend_from_slice(PNG_SIGNATURE);

    let mut pos = 8;
    let mut saw_ihdr = false;
    let mut saw_iend = false;
    while pos < bytes.len() {
        if pos + 12 > bytes.len() {
            return Err(SanitizeError::TruncatedChunk);
        }
        let len = u32::from_be_bytes(bytes[pos..pos + 4].try_into().unwrap()) as usize;
        let chunk_type: [u8; 4] = bytes[pos + 4..pos + 8].try_into().unwrap();
        let data_start = pos + 8;
        let data_end = data_start
            .checked_add(len)
            .ok_or(SanitizeError::TruncatedChunk)?;
        let crc_end = data_end
            .checked_add(4)
            .ok_or(SanitizeError::TruncatedChunk)?;
        if crc_end > bytes.len() {
            return Err(SanitizeError::TruncatedChunk);
        }
        let expected_crc = u32::from_be_bytes(bytes[data_end..crc_end].try_into().unwrap());
        let actual_crc = crc32_ieee(&bytes[pos + 4..data_end]);
        if actual_crc != expected_crc {
            return Err(SanitizeError::BadChunkCrc { chunk_type });
        }
        if chunk_type == *b"IHDR" {
            saw_ihdr = true;
        }
        if chunk_type == *b"IEND" {
            saw_iend = true;
        }
        if ALLOWED_PNG_CHUNKS.contains(&chunk_type) {
            out.extend_from_slice(&bytes[pos..crc_end]);
        }
        pos = crc_end;
        if saw_iend {
            break;
        }
    }
    if !saw_ihdr {
        return Err(SanitizeError::MissingCriticalChunk("IHDR"));
    }
    if !saw_iend {
        return Err(SanitizeError::MissingCriticalChunk("IEND"));
    }
    Ok(out)
}

/// Sanitizes clipboard HTML in pure Rust (single cross-platform implementation, E3):
/// drops executable/embedded elements (`<script>`, `<style>`, `<iframe>`, `<object>`, `<embed>`, `<svg>`),
/// strips inline `on*` event attributes, and neutralizes `javascript:`, `vbscript:`, and `data:text/html` URLs.
pub fn sanitize_html(input: &str) -> Result<String, SanitizeError> {
    if input.len() > MAX_CLIPBOARD_BYTES {
        return Err(SanitizeError::PayloadTooLarge {
            bytes: input.len(),
            max: MAX_CLIPBOARD_BYTES,
        });
    }
    const ALLOWED_TAGS: &[&str] = &[
        "a",
        "b",
        "blockquote",
        "br",
        "code",
        "div",
        "em",
        "h1",
        "h2",
        "h3",
        "h4",
        "h5",
        "h6",
        "hr",
        "i",
        "li",
        "ol",
        "p",
        "pre",
        "span",
        "strong",
        "table",
        "tbody",
        "td",
        "th",
        "thead",
        "tr",
        "u",
        "ul",
    ];
    const DROP_BODY_TAGS: &[&str] = &["script", "style", "iframe", "object", "embed", "svg"];

    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    let mut drop_until: Option<String> = None;

    while i < bytes.len() {
        if bytes[i] == b'<' {
            let Some(rel_end) = input[i..].find('>') else {
                break;
            };
            let raw_tag = &input[i + 1..i + rel_end];
            i += rel_end + 1;

            let trimmed = raw_tag.trim();
            let is_close = trimmed.starts_with('/');
            let body = trimmed.trim_start_matches('/').trim_end_matches('/').trim();
            let tag_name = body
                .split(|c: char| c.is_whitespace())
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();

            if let Some(ref target) = drop_until {
                if is_close && tag_name == *target {
                    drop_until = None;
                }
                continue;
            }

            if !is_close && DROP_BODY_TAGS.contains(&tag_name.as_str()) {
                if !trimmed.ends_with('/') {
                    drop_until = Some(tag_name);
                }
                continue;
            }

            if !ALLOWED_TAGS.contains(&tag_name.as_str()) {
                continue;
            }
            if is_close {
                out.push_str(&format!("</{tag_name}>"));
            } else {
                let attrs_raw = body[tag_name.len()..].trim();
                let safe_attrs = filter_safe_attrs(&tag_name, attrs_raw);
                if safe_attrs.is_empty() {
                    out.push_str(&format!("<{tag_name}>"));
                } else {
                    out.push_str(&format!("<{tag_name} {safe_attrs}>"));
                }
            }
        } else {
            let next_lt = input[i..].find('<').map(|d| i + d).unwrap_or(input.len());
            if drop_until.is_none() {
                out.push_str(&input[i..next_lt]);
            }
            i = next_lt;
        }
    }
    Ok(out)
}

fn filter_safe_attrs(tag: &str, raw: &str) -> String {
    if tag != "a" || raw.is_empty() {
        return String::new();
    }
    // Only allow safe `href` schemes (`https:`, `http:`, `mailto:`) on `<a>`; drop all `on*` and unsafe schemes.
    let lower = raw.to_ascii_lowercase();
    let Some(pos) = lower.find("href=") else {
        return String::new();
    };
    let rest = raw[pos + 5..].trim_start();
    let val = if let Some(after_q) = rest.strip_prefix('"') {
        after_q.split('"').next().unwrap_or("")
    } else if let Some(after_q) = rest.strip_prefix('\'') {
        after_q.split('\'').next().unwrap_or("")
    } else {
        rest.split_whitespace().next().unwrap_or("")
    };
    let clean_scheme: String = val
        .chars()
        .filter(|c| !c.is_whitespace() && !c.is_control())
        .collect::<String>()
        .to_ascii_lowercase();
    if clean_scheme.starts_with("https://")
        || clean_scheme.starts_with("http://")
        || clean_scheme.starts_with("mailto:")
    {
        let escaped = val.replace('"', "&quot;");
        format!("href=\"{escaped}\"")
    } else {
        String::new()
    }
}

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
                _ => {}
            }
        }
        (next, effects)
    }
}

pub fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}
