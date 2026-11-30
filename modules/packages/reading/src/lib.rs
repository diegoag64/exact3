//! `@exact/reading`: Tier-2 maintained article readability extraction and reading-time
//! utility with zero native OS permissions or core-runtime coupling
//! (LLP 1172.008.000 §1.1, `1172.008.000/tier2-isolation`).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_schema::*;
use serde::{Deserialize, Serialize};

pub const PACKAGE_ID: &str = "@exact/reading";
const WORDS_PER_MINUTE: usize = 225;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtractedArticle {
    pub title: Option<String>,
    pub text: String,
    pub word_count: usize,
    pub estimated_read_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReadingError {
    EmptyInput,
    InputTooLarge(usize),
}

pub const MAX_ARTICLE_HTML_BYTES: usize = 4 * 1024 * 1024;

/// Extracts clean article prose, title, word count, and reading time (ms) from HTML
/// while stripping `<script>`, `<style>`, and `<nav>` subtrees.
pub fn extract_article(html: &str) -> Result<ExtractedArticle, ReadingError> {
    if html.trim().is_empty() {
        return Err(ReadingError::EmptyInput);
    }
    if html.len() > MAX_ARTICLE_HTML_BYTES {
        return Err(ReadingError::InputTooLarge(html.len()));
    }
    let title = extract_tag_inner(html, "title").map(|s| normalize_ws(&s));
    let mut cleaned = strip_tag_block(html, "script");
    cleaned = strip_tag_block(&cleaned, "style");
    cleaned = strip_tag_block(&cleaned, "nav");
    let plain = strip_all_tags(&cleaned);
    let text = normalize_ws(&plain);
    let word_count = text.split_whitespace().count();
    let estimated_read_ms = ((word_count as u64) * 60_000).div_ceil(WORDS_PER_MINUTE as u64);
    Ok(ExtractedArticle {
        title,
        text,
        word_count,
        estimated_read_ms,
    })
}

fn extract_tag_inner(html: &str, tag: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let start = lower.find(&open)?;
    let content_start = lower[start..].find('>')? + start + 1;
    let end = lower[content_start..].find(&close)? + content_start;
    Some(html[content_start..end].to_string())
}

fn strip_tag_block(html: &str, tag: &str) -> String {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    loop {
        let lower = rest.to_ascii_lowercase();
        let Some(pos) = lower.find(&open) else {
            out.push_str(rest);
            break;
        };
        out.push_str(&rest[..pos]);
        let after = &rest[pos..];
        let after_lc = &lower[pos..];
        if let Some(end) = after_lc.find(&close) {
            rest = &after[end + close.len()..];
        } else {
            break;
        }
    }
    out
}

fn strip_all_tags(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    for ch in html.chars() {
        match ch {
            '<' => {
                in_tag = true;
                out.push(' ');
            }
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}

fn normalize_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Tier-2 schema verifying zero native permissions, zero bundle contributions, and zero
/// core-runtime host services (`1172.008.000/tier2-isolation`).
pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "Tier-2 article readability extraction with zero native OS permissions.".into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![],
        enums: vec![],
        slices: vec![SliceDecl {
            name: "extract".into(),
            link_unit: "exact_pkg_reading_extract".into(),
            shared_rust_core: Some("exact-pkg-reading".into()),
            host_services: vec![],
            grants: vec![],
            contributions: vec![],
            required_config_keys: vec![],
            doc: "Pure Rust article extraction and reading-time computation.".into(),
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
                    binding: Some("PortableReadingExtractor".into()),
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                })
                .collect(),
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![OperationDecl {
            name: "extractArticle".into(),
            slice: "extract".into(),
            affinity: ExecutionAffinity::Pool,
            sync_from_owner: false,
            args: vec![FieldDecl {
                name: "html".into(),
                ty: TypeRef::String {
                    max_bytes: Some(MAX_ARTICLE_HTML_BYTES as u32),
                },
                optional: false,
                doc: "Article HTML document.".into(),
            }],
            result: TypeRef::String {
                max_bytes: Some(MAX_ARTICLE_HTML_BYTES as u32),
            },
            errors: vec!["EmptyInput".into()],
            resources: vec![],
            coordinators: vec![],
            contention: ContentionPolicy::Queue,
            retain_lease_across_callbacks: false,
            callbacks: vec![],
            durable: None,
            grants: vec![],
            requires_user_activation: false,
            requires_foreground: false,
            doc: "Extract readable plain text from an HTML article.".into(),
        }],
        published_values: vec![],
        streams: vec![],
        views: vec![],
        activation_roots: vec![],
    }
}
