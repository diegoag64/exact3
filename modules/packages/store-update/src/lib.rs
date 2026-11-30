//! `@exact/store-update`: App Store `AppTransaction.shared` environment detection
//! (without inspecting `embedded.mobileprovision`) and Google Play In-App Updates
//! (LLP 1172.008.000 §2, §3.7).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};

pub const PACKAGE_ID: &str = "@exact/store-update";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StoreEnvironment {
    Production,
    Sandbox,
    Xcode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PlayUpdateMode {
    Flexible,
    Immediate,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoreUpdateInfo {
    pub environment: StoreEnvironment,
    pub update_available: bool,
    pub available_version_code: Option<u64>,
    pub priority: u8,
}

/// Maps StoreKit 2 `AppTransaction.shared` environment string without touching
/// `embedded.mobileprovision` (which breaks TestFlight / App Store receipt changes).
pub fn parse_app_transaction_environment(raw: &str) -> Result<StoreEnvironment, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "production" => Ok(StoreEnvironment::Production),
        "sandbox" => Ok(StoreEnvironment::Sandbox),
        "xcode" => Ok(StoreEnvironment::Xcode),
        other => Err(format!("unknown AppTransaction environment {other:?}")),
    }
}

/// Selects immediate vs flexible Play update flow based on priority (0..=5).
pub fn recommended_play_mode(priority: u8, staleness_days: u32) -> PlayUpdateMode {
    if priority >= 4 || staleness_days >= 14 {
        PlayUpdateMode::Immediate
    } else {
        PlayUpdateMode::Flexible
    }
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc:
            "Store-managed binary update checks via AppTransaction.shared and Play In-App Updates."
                .into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![],
        enums: vec![],
        slices: vec![SliceDecl {
            name: "store-update".into(),
            link_unit: "exact_pkg_store_update_core".into(),
            shared_rust_core: Some("exact-pkg-store-update".into()),
            host_services: vec![],
            grants: vec![],
            contributions: vec![],
            required_config_keys: vec![],
            doc: "Store environment detection and store-managed binary updates.".into(),
        }],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: vec![Target::Ios, Target::Macos, Target::Android, Target::Windows],
            targets: vec![
                supported(Target::Ios, "StoreKitAppTransactionUpdate"),
                supported(Target::Macos, "StoreKitAppTransactionUpdate"),
                supported(Target::Android, "PlayInAppUpdateManager"),
                supported(Target::Windows, "MicrosoftStorePackageUpdate"),
                refused(
                    Target::Tvos,
                    "tvOS updates are managed solely by the system.",
                ),
                refused(
                    Target::Web,
                    "Web applications reload directly from the origin.",
                ),
                refused(
                    Target::Linux,
                    "Direct Linux desktop apps use @exact/desktop-update.",
                ),
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![
            op(
                "environment",
                "Query StoreKit AppTransaction.shared or Play store environment.",
            ),
            op(
                "checkUpdate",
                "Query the store for an available binary update.",
            ),
            op("startUpdate", "Launch the store-managed update flow."),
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

fn op(name: &str, doc: &str) -> OperationDecl {
    OperationDecl {
        name: name.into(),
        slice: "store-update".into(),
        affinity: ExecutionAffinity::Pool,
        sync_from_owner: false,
        args: vec![],
        result: TypeRef::String {
            max_bytes: Some(64),
        },
        errors: vec!["StoreUnavailable".into()],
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
pub struct StoreUpdateReducer;

impl L1Reducer for StoreUpdateReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: json!({ "environment": "production", "updateAvailable": false }),
            durable: Json::Null,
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
            match operation.as_str() {
                "environment" => {
                    return (
                        next,
                        vec![ReducerEffect::Reply {
                            request_id: *request_id,
                            result: Ok(state.session["environment"].clone()),
                        }],
                    );
                }
                "checkUpdate" => {
                    return (
                        next,
                        vec![ReducerEffect::Reply {
                            request_id: *request_id,
                            result: Ok(state.session["updateAvailable"].clone()),
                        }],
                    );
                }
                _ => {}
            }
        }
        (next, vec![])
    }
}
