//! `@exact/age-range`: Apple Declared Age Range and Play Age Signals with validated
//! age-threshold gates and zero embedded simulator types (LLP 1172.008.000 §2, §3.7).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};

pub const PACKAGE_ID: &str = "@exact/age-range";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgeRangeSignal {
    pub lower_bound: Option<u8>,
    pub upper_bound: Option<u8>,
    pub verified: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AgeRangeError {
    EmptyThresholds,
    TooManyThresholds(usize),
    InvalidThresholdOrder,
    ThresholdOutOfBounds(u8),
}

/// Validates 1..=3 strictly increasing age thresholds within 1..=99 years.
pub fn validate_thresholds(thresholds: &[u8]) -> Result<(), AgeRangeError> {
    if thresholds.is_empty() {
        return Err(AgeRangeError::EmptyThresholds);
    }
    if thresholds.len() > 3 {
        return Err(AgeRangeError::TooManyThresholds(thresholds.len()));
    }
    let mut prev = 0u8;
    for &age in thresholds {
        if !(1..=99).contains(&age) {
            return Err(AgeRangeError::ThresholdOutOfBounds(age));
        }
        if age <= prev {
            return Err(AgeRangeError::InvalidThresholdOrder);
        }
        prev = age;
    }
    Ok(())
}

/// Maps a verified user age onto the declared bracket defined by `thresholds`.
pub fn bucket_age(age: u8, thresholds: &[u8]) -> Result<AgeRangeSignal, AgeRangeError> {
    validate_thresholds(thresholds)?;
    let mut lower = None;
    let mut upper = None;
    for &t in thresholds {
        if age < t {
            upper = Some(t.saturating_sub(1));
            break;
        }
        lower = Some(t);
    }
    Ok(AgeRangeSignal {
        lower_bound: lower,
        upper_bound: upper,
        verified: true,
    })
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "OS-declared age-range bracket queries for regulatory compliance.".into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![],
        enums: vec![],
        slices: vec![SliceDecl {
            name: "age-range".into(),
            link_unit: "exact_pkg_age_range_core".into(),
            shared_rust_core: Some("exact-pkg-age-range".into()),
            host_services: vec![],
            grants: vec![],
            contributions: vec![],
            required_config_keys: vec![],
            doc: "Declared Age Range and Play Age Signals queries.".into(),
        }],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: vec![Target::Ios, Target::Macos, Target::Android],
            targets: vec![
                supported(Target::Ios, "AppleDeclaredAgeRange"),
                supported(Target::Macos, "AppleDeclaredAgeRange"),
                supported(Target::Android, "PlayAgeSignals"),
                refused(
                    Target::Tvos,
                    "tvOS does not expose Declared Age Range prompts.",
                ),
                refused(
                    Target::Web,
                    "Web browsers do not provide OS age-range signals.",
                ),
                refused(
                    Target::Linux,
                    "Desktop Linux does not provide OS age-range signals.",
                ),
                refused(
                    Target::Windows,
                    "Desktop Windows does not provide OS age-range signals.",
                ),
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![OperationDecl {
            name: "requestAgeRange".into(),
            slice: "age-range".into(),
            affinity: ExecutionAffinity::Main,
            sync_from_owner: false,
            args: vec![],
            result: TypeRef::String {
                max_bytes: Some(64),
            },
            errors: vec!["EmptyThresholds".into(), "InvalidThresholdOrder".into()],
            resources: vec![],
            coordinators: vec![],
            contention: ContentionPolicy::Busy,
            retain_lease_across_callbacks: false,
            callbacks: vec![],
            durable: None,
            grants: vec![],
            requires_user_activation: true,
            requires_foreground: true,
            doc: "Request the user's declared age bracket for up to three age gates.".into(),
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
pub struct AgeRangeReducer;

impl L1Reducer for AgeRangeReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: json!({ "lastBracket": null }),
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
            ..
        } = input
        {
            if operation == "requestAgeRange" {
                next.session["lastBracket"] = json!("18+");
                return (
                    next,
                    vec![ReducerEffect::Reply {
                        request_id: *request_id,
                        result: Ok(json!("18+")),
                    }],
                );
            }
        }
        (next, vec![])
    }
}
