//! `@exact/app-icon`: Alternate app icons validated against declared icon sets
//! (LLP 1172.008.000 §2, §3.7).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde_json::{json, Value as Json};
use std::collections::BTreeSet;

pub const PACKAGE_ID: &str = "@exact/app-icon";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppIconError {
    UndeclaredIcon(String),
}

/// Validates an alternate icon name against the app's declared icon catalog (`None` = default).
pub fn validate_icon_choice(
    declared_icons: &BTreeSet<String>,
    requested: Option<&str>,
) -> Result<(), AppIconError> {
    if let Some(name) = requested {
        if !declared_icons.contains(name) {
            return Err(AppIconError::UndeclaredIcon(name.into()));
        }
    }
    Ok(())
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "Switch the installed application icon among declared alternate icon sets.".into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![],
        enums: vec![],
        slices: vec![SliceDecl {
            name: "icon".into(),
            link_unit: "exact_pkg_app_icon_core".into(),
            shared_rust_core: Some("exact-pkg-app-icon".into()),
            host_services: vec![],
            grants: vec![],
            contributions: vec![],
            required_config_keys: vec![],
            doc: "Alternate application icon selection.".into(),
        }],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: vec![Target::Ios, Target::Macos, Target::Android],
            targets: vec![
                supported(Target::Ios, "UIApplicationAlternateIcon"),
                supported(Target::Macos, "NSApplicationIconImage"),
                supported(Target::Android, "ActivityAliasIcon"),
                refused(
                    Target::Tvos,
                    "tvOS does not support alternate launcher icons.",
                ),
                refused(
                    Target::Web,
                    "Web browsers do not support switching installed app icons.",
                ),
                refused(
                    Target::Linux,
                    "Linux desktop icons are fixed in installed .desktop files.",
                ),
                refused(
                    Target::Windows,
                    "Windows packaged app icons are fixed in manifest.",
                ),
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![
            op(
                "getIcon",
                TypeRef::Option {
                    inner: Box::new(TypeRef::String {
                        max_bytes: Some(64),
                    }),
                },
                "Return active alternate icon name or null for default.",
            ),
            op(
                "setIcon",
                TypeRef::Unit,
                "Activate a declared alternate icon or null for default.",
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

fn op(name: &str, result: TypeRef, doc: &str) -> OperationDecl {
    OperationDecl {
        name: name.into(),
        slice: "icon".into(),
        affinity: ExecutionAffinity::Main,
        sync_from_owner: false,
        args: vec![],
        result,
        errors: vec!["UndeclaredIcon".into()],
        resources: vec![],
        coordinators: vec![],
        contention: ContentionPolicy::Queue,
        retain_lease_across_callbacks: false,
        callbacks: vec![],
        durable: None,
        grants: vec![],
        requires_user_activation: false,
        requires_foreground: true,
        doc: doc.into(),
    }
}

#[derive(Default)]
pub struct AppIconReducer;

impl L1Reducer for AppIconReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: Json::Null,
            durable: json!({ "icon": null }),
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
                "setIcon" => {
                    next.durable["icon"] = args.get("name").cloned().unwrap_or(Json::Null);
                    return (
                        next,
                        vec![ReducerEffect::Reply {
                            request_id: *request_id,
                            result: Ok(Json::Null),
                        }],
                    );
                }
                "getIcon" => {
                    return (
                        next,
                        vec![ReducerEffect::Reply {
                            request_id: *request_id,
                            result: Ok(state.durable["icon"].clone()),
                        }],
                    );
                }
                _ => {}
            }
        }
        (next, vec![])
    }
}
