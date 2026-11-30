//! `@exact/store-review`: StoreKit `AppStore.requestReview` and Play In-App Review
//! with annual quota and cooldown enforcement (LLP 1172.008.000 §2, §3.7).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};

pub const PACKAGE_ID: &str = "@exact/store-review";
pub const MAX_ANNUAL_PROMPTS: usize = 3;
pub const COOLDOWN_MS: u64 = 14 * 24 * 60 * 60 * 1_000;
pub const YEAR_MS: u64 = 365 * 24 * 60 * 60 * 1_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ReviewPromptDecision {
    Show,
    ThrottledCooldown,
    ThrottledAnnualQuota,
}

/// Evaluates whether an in-app review prompt is eligible under store rate-limit rules.
pub fn evaluate_prompt_eligibility(history_ms: &[u64], now_ms: u64) -> ReviewPromptDecision {
    let recent: Vec<u64> = history_ms
        .iter()
        .copied()
        .filter(|&t| t <= now_ms && now_ms.saturating_sub(t) < YEAR_MS)
        .collect();
    if recent.len() >= MAX_ANNUAL_PROMPTS {
        return ReviewPromptDecision::ThrottledAnnualQuota;
    }
    if recent
        .iter()
        .any(|&t| now_ms.saturating_sub(t) < COOLDOWN_MS)
    {
        return ReviewPromptDecision::ThrottledCooldown;
    }
    ReviewPromptDecision::Show
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "Native App Store and Google Play in-app review prompts.".into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![],
        enums: vec![],
        slices: vec![SliceDecl {
            name: "review".into(),
            link_unit: "exact_pkg_store_review_core".into(),
            shared_rust_core: Some("exact-pkg-store-review".into()),
            host_services: vec![],
            grants: vec![],
            contributions: vec![],
            required_config_keys: vec![],
            doc: "In-app store review prompt requests.".into(),
        }],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: vec![Target::Ios, Target::Macos, Target::Android, Target::Windows],
            targets: vec![
                supported(Target::Ios, "StoreKitRequestReview"),
                supported(Target::Macos, "StoreKitRequestReview"),
                supported(Target::Android, "PlayInAppReview"),
                supported(Target::Windows, "StoreContextRatingDialog"),
                refused(
                    Target::Tvos,
                    "tvOS does not show StoreKit in-app review dialogs.",
                ),
                refused(
                    Target::Web,
                    "Web browsers do not have a platform app store review dialog.",
                ),
                refused(
                    Target::Linux,
                    "Desktop Linux does not expose a uniform store review sheet.",
                ),
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![OperationDecl {
            name: "requestReview".into(),
            slice: "review".into(),
            affinity: ExecutionAffinity::Main,
            sync_from_owner: false,
            args: vec![],
            result: TypeRef::String {
                max_bytes: Some(32),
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
            requires_foreground: true,
            doc: "Ask the platform store to present an in-app review prompt if eligible.".into(),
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
pub struct StoreReviewReducer;

impl L1Reducer for StoreReviewReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: Json::Null,
            durable: json!({ "prompts": [] }),
        }
    }

    fn step(
        &self,
        state: &ReducerState,
        input: &ReducerInput,
        env: &StepEnv,
    ) -> (ReducerState, Vec<ReducerEffect>) {
        let mut next = state.clone();
        if let ReducerInput::Call {
            request_id,
            operation,
            ..
        } = input
        {
            if operation == "requestReview" {
                let history: Vec<u64> = next.durable["prompts"]
                    .as_array()
                    .map(|a| a.iter().filter_map(Json::as_u64).collect())
                    .unwrap_or_default();
                let decision = evaluate_prompt_eligibility(&history, env.now_ms);
                if decision == ReviewPromptDecision::Show {
                    if let Some(arr) = next.durable["prompts"].as_array_mut() {
                        arr.push(json!(env.now_ms));
                    }
                }
                return (
                    next,
                    vec![ReducerEffect::Reply {
                        request_id: *request_id,
                        result: Ok(json!(decision)),
                    }],
                );
            }
        }
        (next, vec![])
    }
}
