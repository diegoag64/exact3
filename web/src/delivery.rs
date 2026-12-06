//! Opt-in signed web delivery attachment (LLP 1172.014 E1, E4, E5; LLP 1193 D1; P9).
//!
//! Apps without `delivery.json` (and fragment builds) emit zero delivery files and zero extra bytes.
#![forbid(unsafe_code)]

use crate::diagnostic::{refusal, IO};
use exact_delivery::DeliveryBootstrap;
use exact_diag::Diagnostic;
use std::collections::BTreeMap;
use std::path::Path;

const DELIVERY_JS: &str = include_str!("delivery.js");

/// Reads and validates `app_dir/delivery.json` (skipping fragments), folding its canonical bytes
/// into `digest` when present so `inputs_sha256` and `check()` reflect delivery configuration.
pub(crate) fn prepare_for_build(
    app_dir: &Path,
    is_fragment: bool,
    digest: &mut sha2::Sha256,
) -> Result<Option<Vec<u8>>, Box<Diagnostic>> {
    use sha2::Digest;
    if is_fragment {
        return Ok(None);
    }
    let Some(canonical) = prepare(app_dir)? else {
        return Ok(None);
    };
    digest.update(b"exact-delivery.json\0");
    digest.update((canonical.len() as u64).to_le_bytes());
    digest.update(&canonical);
    Ok(Some(canonical))
}

/// Reads and validates `app_dir/delivery.json` using the unified author-facing schema
/// (including `exact_trust::verify_root_self_signature`), returning canonical JSON bytes
/// if and only if the app opted in.
pub(crate) fn prepare(app_dir: &Path) -> Result<Option<Vec<u8>>, Box<Diagnostic>> {
    let config_path = app_dir.join("delivery.json");
    if !config_path.is_file() {
        return Ok(None);
    }
    let raw = std::fs::read(&config_path).map_err(|e| {
        Box::new(refusal(
            IO,
            format!("Cannot read delivery.json: {e}"),
            "Provide a readable UTF-8 delivery.json or remove it to disable web delivery",
        ))
    })?;
    let (cfg, _) = DeliveryBootstrap::parse_and_validate(&raw).map_err(|e| {
        Box::new(refusal(
            IO,
            format!("Invalid delivery.json: {e}"),
            "Fix delivery.json fields or signed root_text (exact-trust-v1:root)",
        ))
    })?;
    let canonical = serde_json::to_vec(&cfg).map_err(|e| {
        Box::new(refusal(
            IO,
            format!("Cannot serialize delivery.json: {e}"),
            "Verify delivery.json contains valid UTF-8 values",
        ))
    })?;
    Ok(Some(canonical))
}

/// Computes the relative path prefix from an HTML document's output path to the site root.
fn relative_prefix(html_path: &str) -> String {
    let depth = html_path.matches('/').count();
    if depth == 0 {
        "./".to_string()
    } else {
        "../".repeat(depth)
    }
}

/// Attaches `delivery.json`, `delivery.js`, and depth-appropriate module script tags into
/// every prepared HTML document before `lowering_witness` is computed.
pub(crate) fn attach_prepared(canonical: Vec<u8>, files: &mut BTreeMap<String, Vec<u8>>) {
    files.insert("delivery.json".into(), canonical);
    files.insert("delivery.js".into(), DELIVERY_JS.as_bytes().to_vec());
    for (name, bytes) in files.iter_mut() {
        if !name.ends_with(".html") {
            continue;
        }
        if let Ok(html) = std::str::from_utf8(bytes) {
            if let Some(pos) = html.rfind("</body>") {
                let prefix = relative_prefix(name);
                let tag = format!(
                    r#"<script type="module" src="{prefix}delivery.js" data-exact-delivery="{prefix}delivery.json"></script>"#
                );
                let mut updated = String::with_capacity(html.len() + tag.len());
                updated.push_str(&html[..pos]);
                updated.push_str(&tag);
                updated.push_str(&html[pos..]);
                *bytes = updated.into_bytes();
            }
        }
    }
}
