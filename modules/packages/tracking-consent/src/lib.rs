//! `@exact/tracking-consent`: Apple App Tracking Transparency authorization with
//! closure-scoped `NSUserTrackingUsageDescription` validation (LLP 1172.008.000 §2, §3.7).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};

pub const PACKAGE_ID: &str = "@exact/tracking-consent";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TrackingStatus {
    NotDetermined,
    Restricted,
    Denied,
    Authorized,
}

/// Validates that `NSUserTrackingUsageDescription` is present and non-empty before ATT prompt.
pub fn validate_usage_description(desc: &str) -> Result<(), String> {
    if desc.trim().is_empty() {
        return Err("NSUserTrackingUsageDescription must be non-empty".into());
    }
    Ok(())
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "Apple App Tracking Transparency authorization queries and prompts.".into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![],
        enums: vec![],
        slices: vec![SliceDecl {
            name: "att".into(),
            link_unit: "exact_pkg_tracking_consent_core".into(),
            shared_rust_core: Some("exact-pkg-tracking-consent".into()),
            host_services: vec![],
            grants: vec![],
            contributions: vec![BundleContribution::InfoPlist {
                key: "NSUserTrackingUsageDescription".into(),
                value: "Configured via app.json trackingUsageDescription.".into(),
            }],
            required_config_keys: vec!["usageDescription".into()],
            doc: "App Tracking Transparency status and consent dialog.".into(),
        }],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: vec![Target::Ios, Target::Tvos],
            targets: vec![
                supported(Target::Ios, "ATTrackingManagerProvider"),
                supported(Target::Tvos, "ATTrackingManagerProvider"),
                refused(
                    Target::Macos,
                    "macOS does not require ATT prompts for standard apps.",
                ),
                refused(
                    Target::Android,
                    "Android uses advertising ID settings rather than ATT.",
                ),
                refused(Target::Web, "Web browsers do not expose Apple ATT."),
                refused(Target::Linux, "Linux does not expose Apple ATT."),
                refused(Target::Windows, "Windows does not expose Apple ATT."),
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![
            op(
                "status",
                false,
                "Read current ATT status without presenting a dialog.",
            ),
            op(
                "request",
                true,
                "Request ATT authorization when status is not-determined.",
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

fn op(name: &str, requires_foreground: bool, doc: &str) -> OperationDecl {
    OperationDecl {
        name: name.into(),
        slice: "att".into(),
        affinity: ExecutionAffinity::Main,
        sync_from_owner: false,
        args: vec![],
        result: TypeRef::String {
            max_bytes: Some(24),
        },
        errors: vec![],
        resources: vec![],
        coordinators: vec![],
        contention: ContentionPolicy::Busy,
        retain_lease_across_callbacks: false,
        callbacks: vec![],
        durable: None,
        grants: vec![],
        requires_user_activation: false,
        requires_foreground,
        doc: doc.into(),
    }
}

#[derive(Default)]
pub struct TrackingConsentReducer;

impl L1Reducer for TrackingConsentReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: Json::Null,
            durable: json!({ "status": "not-determined" }),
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
                "status" => {
                    return (
                        next,
                        vec![ReducerEffect::Reply {
                            request_id: *request_id,
                            result: Ok(state.durable["status"].clone()),
                        }],
                    );
                }
                "request" => {
                    if state.durable["status"].as_str() == Some("not-determined") {
                        let outcome = args
                            .get("outcome")
                            .and_then(Json::as_str)
                            .unwrap_or("denied");
                        next.durable["status"] = json!(outcome);
                    }
                    let status = next.durable["status"].clone();
                    return (
                        next,
                        vec![ReducerEffect::Reply {
                            request_id: *request_id,
                            result: Ok(status),
                        }],
                    );
                }
                _ => {}
            }
        }
        (next, vec![])
    }
}
