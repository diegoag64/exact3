//! `@exact/compose`: Native mail and SMS compose sheets with honest Windows refusal
//! and validated recipient/attachment envelopes (LLP 1172.008.000 §2, §3.7).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};

pub const PACKAGE_ID: &str = "@exact/compose";
pub const MAX_RECIPIENTS: usize = 64;
pub const MAX_ATTACHMENTS: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ComposeChannel {
    Mail,
    Sms,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComposeDraft {
    pub channel: ComposeChannel,
    pub recipients: Vec<String>,
    pub subject: Option<String>,
    pub body: String,
    pub attachment_uris: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ComposeError {
    TooManyRecipients(usize),
    TooManyAttachments(usize),
    InvalidRecipient(String),
    InvalidAttachmentUri(String),
}

/// Validates a mail or SMS compose draft prior to launching the OS compose sheet.
pub fn validate_draft(draft: &ComposeDraft) -> Result<(), ComposeError> {
    if draft.recipients.len() > MAX_RECIPIENTS {
        return Err(ComposeError::TooManyRecipients(draft.recipients.len()));
    }
    if draft.attachment_uris.len() > MAX_ATTACHMENTS {
        return Err(ComposeError::TooManyAttachments(
            draft.attachment_uris.len(),
        ));
    }
    for rec in &draft.recipients {
        let trimmed = rec.trim();
        let valid = match draft.channel {
            ComposeChannel::Mail => {
                let mut parts = trimmed.split('@');
                match (parts.next(), parts.next(), parts.next()) {
                    (Some(local), Some(domain), None) => {
                        !local.is_empty()
                            && !domain.is_empty()
                            && domain.contains('.')
                            && !trimmed.chars().any(char::is_whitespace)
                    }
                    _ => false,
                }
            }
            ComposeChannel::Sms => {
                !trimmed.is_empty()
                    && trimmed.len() <= 32
                    && trimmed
                        .chars()
                        .all(|c| c.is_ascii_digit() || matches!(c, '+' | '-' | ' ' | '(' | ')'))
            }
        };
        if !valid {
            return Err(ComposeError::InvalidRecipient(rec.clone()));
        }
    }
    for uri in &draft.attachment_uris {
        if !uri.starts_with("doc:/") || uri.contains("..") {
            return Err(ComposeError::InvalidAttachmentUri(uri.clone()));
        }
    }
    Ok(())
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "Native OS mail and SMS compose sheets with honest Windows refusal.".into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![],
        enums: vec![],
        slices: vec![SliceDecl {
            name: "compose".into(),
            link_unit: "exact_pkg_compose_core".into(),
            shared_rust_core: Some("exact-pkg-compose".into()),
            host_services: vec![],
            grants: vec![],
            contributions: vec![],
            required_config_keys: vec![],
            doc: "System mail and SMS compose dialogs.".into(),
        }],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: vec![Target::Ios, Target::Macos, Target::Android],
            targets: vec![
                supported(Target::Ios, "AppleMessageUICompose"),
                supported(Target::Macos, "AppleSharingServiceCompose"),
                supported(Target::Android, "AndroidIntentCompose"),
                refused(
                    Target::Tvos,
                    "tvOS does not provide mail or SMS compose sheets.",
                ),
                refused(
                    Target::Web,
                    "Web browsers use mailto:/sms: links rather than compose sheets.",
                ),
                refused(
                    Target::Linux,
                    "Desktop Linux lacks a uniform embedded compose sheet.",
                ),
                refused(
                    Target::Windows,
                    "Windows does not expose an embedded mail/SMS compose sheet.",
                ),
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![OperationDecl {
            name: "compose".into(),
            slice: "compose".into(),
            affinity: ExecutionAffinity::Main,
            sync_from_owner: false,
            args: vec![],
            result: TypeRef::String {
                max_bytes: Some(16),
            },
            errors: vec!["InvalidRecipient".into(), "InvalidAttachmentUri".into()],
            resources: vec![],
            coordinators: vec![],
            contention: ContentionPolicy::Busy,
            retain_lease_across_callbacks: false,
            callbacks: vec![],
            durable: None,
            grants: vec![],
            requires_user_activation: true,
            requires_foreground: true,
            doc: "Present the native mail or SMS compose sheet.".into(),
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
        receipt_class: ReceiptClass::Attended,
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
        receipt_class: ReceiptClass::Attended,
    }
}

#[derive(Default)]
pub struct ComposeReducer;

impl L1Reducer for ComposeReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: json!({ "sentCount": 0 }),
            durable: Json::Null,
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
            if operation == "compose" {
                let outcome = args.get("outcome").and_then(Json::as_str).unwrap_or("sent");
                if outcome == "sent" {
                    let c = next.session["sentCount"].as_u64().unwrap_or(0) + 1;
                    next.session["sentCount"] = json!(c);
                }
                return (
                    next,
                    vec![ReducerEffect::Reply {
                        request_id: *request_id,
                        result: Ok(json!(outcome)),
                    }],
                );
            }
        }
        (next, vec![])
    }
}
