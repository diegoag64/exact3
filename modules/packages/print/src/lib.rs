//! `@exact/print`: Native OS print dialogs and deterministic paginated PDF-1.4 export
//! across all desktop, mobile, and web platforms (LLP 1172.008.000 §3.7, LLP 1133.024).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};

pub const PACKAGE_ID: &str = "@exact/print";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageSizePt {
    pub width_pt: u32,
    pub height_pt: u32,
}

impl PageSizePt {
    pub const US_LETTER: Self = Self {
        width_pt: 612,
        height_pt: 792,
    };
    pub const A4: Self = Self {
        width_pt: 595,
        height_pt: 842,
    };
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PrintError {
    EmptyDocument,
    InvalidPageSize,
}

/// Renders one or more plain-text pages into a valid, self-contained PDF-1.4 document with
/// accurate byte-offset cross-reference (`xref`) table and `%%EOF` trailer.
pub fn export_paginated_pdf(pages: &[&str], size: PageSizePt) -> Result<Vec<u8>, PrintError> {
    if pages.is_empty() {
        return Err(PrintError::EmptyDocument);
    }
    if size.width_pt < 72 || size.height_pt < 72 {
        return Err(PrintError::InvalidPageSize);
    }
    let mut out = Vec::new();
    out.extend_from_slice(b"%PDF-1.4\n");
    let mut offsets = vec![0usize]; // obj 0 free

    // Object 1: Catalog, Object 2: Pages, Object 3: Font Helvetica.
    let page_count = pages.len();
    let first_page_obj = 4usize;
    let kids: String = (0..page_count)
        .map(|i| format!("{} 0 R", first_page_obj + i * 2))
        .collect::<Vec<_>>()
        .join(" ");

    push_obj(
        &mut out,
        &mut offsets,
        1,
        "<< /Type /Catalog /Pages 2 0 R >>",
    );
    push_obj(
        &mut out,
        &mut offsets,
        2,
        &format!("<< /Type /Pages /Kids [ {kids} ] /Count {page_count} >>"),
    );
    push_obj(
        &mut out,
        &mut offsets,
        3,
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    );

    for (i, text) in pages.iter().enumerate() {
        let page_obj = first_page_obj + i * 2;
        let content_obj = page_obj + 1;
        let escaped = escape_pdf_string(text);
        let y = size.height_pt.saturating_sub(72);
        let stream = format!("BT /F1 12 Tf 72 {y} Td ({escaped}) Tj ET");
        push_obj(
            &mut out,
            &mut offsets,
            page_obj,
            &format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Resources << /Font << /F1 3 0 R >> >> /Contents {content_obj} 0 R >>",
                size.width_pt, size.height_pt
            ),
        );
        push_obj(
            &mut out,
            &mut offsets,
            content_obj,
            &format!(
                "<< /Length {} >>\nstream\n{stream}\nendstream",
                stream.len()
            ),
        );
    }

    let xref_pos = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n", offsets.len()).as_bytes());
    out.extend_from_slice(b"0000000000 65535 f \n");
    for off in &offsets[1..] {
        out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n",
            offsets.len()
        )
        .as_bytes(),
    );
    Ok(out)
}

fn push_obj(out: &mut Vec<u8>, offsets: &mut Vec<usize>, num: usize, body: &str) {
    offsets.push(out.len());
    out.extend_from_slice(format!("{num} 0 obj\n{body}\nendobj\n").as_bytes());
}

fn escape_pdf_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '(' => out.push_str("\\("),
            ')' => out.push_str("\\)"),
            '\r' | '\n' => out.push(' '),
            c if c.is_ascii() => out.push(c),
            _ => out.push('?'),
        }
    }
    out
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "Native OS print dialogs and paginated PDF export (LLP 1133.024).".into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![],
        enums: vec![],
        slices: vec![
            SliceDecl {
                name: "pdf".into(),
                link_unit: "exact_pkg_print_pdf".into(),
                shared_rust_core: Some("exact-pkg-print".into()),
                host_services: vec![],
                grants: vec![],
                contributions: vec![],
                required_config_keys: vec![],
                doc: "Headless paginated PDF export.".into(),
            },
            SliceDecl {
                name: "dialog".into(),
                link_unit: "exact_pkg_print_dialog".into(),
                shared_rust_core: Some("exact-pkg-print".into()),
                host_services: vec![],
                grants: vec![],
                contributions: vec![],
                required_config_keys: vec![],
                doc: "Interactive OS print dialog.".into(),
            },
        ],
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
            targets: vec![
                supported(Target::Ios, "UIPrintInteractionController"),
                supported(Target::Macos, "NSPrintOperation"),
                supported(Target::Android, "AndroidPrintManager"),
                supported(Target::Web, "WindowPrintAndPdf"),
                supported(Target::Linux, "XdgPrintPortal"),
                supported(Target::Windows, "WinRtPrintManager"),
                refused(Target::Tvos, "Printing is unavailable on tvOS."),
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![
            OperationDecl {
                name: "exportPdf".into(),
                slice: "pdf".into(),
                affinity: ExecutionAffinity::Pool,
                sync_from_owner: false,
                args: vec![],
                result: TypeRef::Bytes {
                    max_bytes: Some(16_777_216),
                },
                errors: vec!["EmptyDocument".into()],
                resources: vec![],
                coordinators: vec![],
                contention: ContentionPolicy::Queue,
                retain_lease_across_callbacks: false,
                callbacks: vec![],
                durable: None,
                grants: vec![],
                requires_user_activation: false,
                requires_foreground: false,
                doc: "Render paginated PDF bytes.".into(),
            },
            OperationDecl {
                name: "print".into(),
                slice: "dialog".into(),
                affinity: ExecutionAffinity::Main,
                sync_from_owner: false,
                args: vec![],
                result: TypeRef::Unit,
                errors: vec!["Cancelled".into()],
                resources: vec![ResourceKey::new(PACKAGE_ID, "print-dialog")],
                coordinators: vec![],
                contention: ContentionPolicy::Busy,
                retain_lease_across_callbacks: false,
                callbacks: vec![],
                durable: None,
                grants: vec![],
                requires_user_activation: true,
                requires_foreground: true,
                doc: "Present native OS print dialog.".into(),
            },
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
pub struct PrintReducer;

impl L1Reducer for PrintReducer {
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
            ..
        } = input
        {
            if operation == "print" {
                return (
                    next,
                    vec![ReducerEffect::Reply {
                        request_id: *request_id,
                        result: Ok(Json::Null),
                    }],
                );
            }
        }
        (next, vec![])
    }
}
