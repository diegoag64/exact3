//! `@exact/quick-actions`: Home-screen and taskbar shortcut items where Android
//! safely ignores `apple_symbol` rather than crashing or failing icon lookup
//! (LLP 1172.008.000 §2, §3.7).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};
use std::collections::BTreeSet;

pub const PACKAGE_ID: &str = "@exact/quick-actions";
pub const MAX_MOBILE_SHORTCUTS: usize = 4;
pub const MAX_DESKTOP_SHORTCUTS: usize = 10;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickActionItem {
    pub id: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub route: String,
    pub apple_symbol: Option<String>,
    pub android_icon: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedAndroidShortcut {
    pub id: String,
    pub short_label: String,
    pub route: String,
    pub icon_resource: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QuickActionError {
    EmptyIdOrTitle,
    DuplicateId(String),
    InvalidRoute(String),
    TooManyItems { max: usize, got: usize },
}

pub fn max_items_for_target(target: Target) -> usize {
    match target {
        Target::Ios | Target::Android => MAX_MOBILE_SHORTCUTS,
        _ => MAX_DESKTOP_SHORTCUTS,
    }
}

/// Validates shortcut items for the target platform.
pub fn validate_quick_actions(
    items: &[QuickActionItem],
    target: Target,
) -> Result<(), QuickActionError> {
    let max = max_items_for_target(target);
    if items.len() > max {
        return Err(QuickActionError::TooManyItems {
            max,
            got: items.len(),
        });
    }
    let mut ids = BTreeSet::new();
    for item in items {
        if item.id.trim().is_empty() || item.title.trim().is_empty() {
            return Err(QuickActionError::EmptyIdOrTitle);
        }
        if !ids.insert(item.id.clone()) {
            return Err(QuickActionError::DuplicateId(item.id.clone()));
        }
        if !item.route.starts_with('/') {
            return Err(QuickActionError::InvalidRoute(item.route.clone()));
        }
    }
    Ok(())
}

/// Projects shortcut items for Android `ShortcutManager`, explicitly ignoring `apple_symbol`.
pub fn project_android_shortcuts(
    items: &[QuickActionItem],
) -> Result<Vec<ResolvedAndroidShortcut>, QuickActionError> {
    validate_quick_actions(items, Target::Android)?;
    Ok(items
        .iter()
        .map(|i| ResolvedAndroidShortcut {
            id: i.id.clone(),
            short_label: i.title.clone(),
            route: i.route.clone(),
            icon_resource: i.android_icon.clone(),
        })
        .collect())
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "Home-screen and taskbar quick action shortcuts.".into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![],
        enums: vec![],
        slices: vec![SliceDecl {
            name: "shortcuts".into(),
            link_unit: "exact_pkg_quick_actions_core".into(),
            shared_rust_core: Some("exact-pkg-quick-actions".into()),
            host_services: vec![],
            grants: vec![],
            contributions: vec![],
            required_config_keys: vec![],
            doc: "Dynamic launcher quick actions.".into(),
        }],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: vec![Target::Ios, Target::Macos, Target::Android, Target::Windows],
            targets: vec![
                supported(Target::Ios, "UIApplicationShortcutItems"),
                supported(Target::Macos, "DockQuickActions"),
                supported(Target::Android, "ShortcutManagerCompat"),
                supported(Target::Windows, "JumpListQuickActions"),
                refused(Target::Tvos, "tvOS does not expose launcher quick actions."),
                refused(
                    Target::Web,
                    "Web shortcuts are declared statically in manifest.",
                ),
                refused(
                    Target::Linux,
                    "Linux desktop actions are declared in .desktop files.",
                ),
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![
            OperationDecl {
                name: "setShortcuts".into(),
                slice: "shortcuts".into(),
                affinity: ExecutionAffinity::Main,
                sync_from_owner: false,
                args: vec![],
                result: TypeRef::Unit,
                errors: vec!["TooManyItems".into(), "DuplicateId".into()],
                resources: vec![],
                coordinators: vec![],
                contention: ContentionPolicy::Queue,
                retain_lease_across_callbacks: false,
                callbacks: vec![],
                durable: None,
                grants: vec![],
                requires_user_activation: false,
                requires_foreground: false,
                doc: "Replace dynamic launcher quick actions.".into(),
            },
            OperationDecl {
                name: "clearShortcuts".into(),
                slice: "shortcuts".into(),
                affinity: ExecutionAffinity::Main,
                sync_from_owner: false,
                args: vec![],
                result: TypeRef::Unit,
                errors: vec![],
                resources: vec![],
                coordinators: vec![],
                contention: ContentionPolicy::Queue,
                retain_lease_across_callbacks: false,
                callbacks: vec![],
                durable: None,
                grants: vec![],
                requires_user_activation: false,
                requires_foreground: false,
                doc: "Remove all dynamic launcher quick actions.".into(),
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

#[derive(Default)]
pub struct QuickActionsReducer;

impl L1Reducer for QuickActionsReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: Json::Null,
            durable: json!({ "items": [] }),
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
                "setShortcuts" => {
                    next.durable["items"] = args.get("items").cloned().unwrap_or_else(|| json!([]));
                    return (
                        next,
                        vec![ReducerEffect::Reply {
                            request_id: *request_id,
                            result: Ok(Json::Null),
                        }],
                    );
                }
                "clearShortcuts" => {
                    next.durable["items"] = json!([]);
                    return (
                        next,
                        vec![ReducerEffect::Reply {
                            request_id: *request_id,
                            result: Ok(Json::Null),
                        }],
                    );
                }
                _ => {}
            }
        }
        (next, vec![])
    }
}
