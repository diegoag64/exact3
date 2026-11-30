//! `@exact/desktop-shell`: Merged desktop Dock/taskbar, Tray/Status items,
//! activation policy, autostart (`SMAppService` / MSIX `StartupTask` / XDG Background),
//! and `onSecondInstance` / `relaunch` across macOS, Windows, and Linux
//! (LLP 1172.008.000 §3.4).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};
use std::collections::BTreeMap;

pub const PACKAGE_ID: &str = "@exact/desktop-shell";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ActivationPolicy {
    Regular,
    Accessory,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AttentionKind {
    Informational,
    Critical,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TaskbarProgress {
    None,
    Indeterminate,
    Normal(f64),
    Paused(f64),
    Error(f64),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeMenuItem {
    pub id: String,
    pub label: String,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrayItemSpec {
    pub id: String,
    pub title: String,
    pub tooltip: String,
    pub template_icon: bool,
    pub popover_window_id: Option<u64>,
    pub menu: Vec<NativeMenuItem>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DesktopShellError {
    Destroyed,
    DuplicateTrayId(String),
    UnknownTrayId(String),
    InvalidProgress,
    InvalidMenuItem(String),
}

/// Session-scoped desktop shell state managing tray items, dock/taskbar badges & progress,
/// activation policy, autostart toggle, second-instance payloads, and deterministic `destroy()`.
pub struct DesktopShellSession {
    destroyed: bool,
    activation_policy: ActivationPolicy,
    autostart_enabled: bool,
    badge: Option<String>,
    progress: TaskbarProgress,
    attention: Option<AttentionKind>,
    tray_items: BTreeMap<String, TrayItemSpec>,
    second_instance_args: Vec<Vec<String>>,
    relaunch_requested: bool,
}

impl Default for DesktopShellSession {
    fn default() -> Self {
        Self {
            destroyed: false,
            activation_policy: ActivationPolicy::Regular,
            autostart_enabled: false,
            badge: None,
            progress: TaskbarProgress::None,
            attention: None,
            tray_items: BTreeMap::new(),
            second_instance_args: Vec::new(),
            relaunch_requested: false,
        }
    }
}

impl DesktopShellSession {
    pub fn set_activation_policy(
        &mut self,
        policy: ActivationPolicy,
    ) -> Result<(), DesktopShellError> {
        if self.destroyed {
            return Err(DesktopShellError::Destroyed);
        }
        self.activation_policy = policy;
        Ok(())
    }

    pub fn set_autostart(&mut self, enabled: bool) -> Result<(), DesktopShellError> {
        if self.destroyed {
            return Err(DesktopShellError::Destroyed);
        }
        self.autostart_enabled = enabled;
        Ok(())
    }

    pub fn set_badge(&mut self, badge: Option<String>) -> Result<(), DesktopShellError> {
        if self.destroyed {
            return Err(DesktopShellError::Destroyed);
        }
        self.badge = badge;
        Ok(())
    }

    pub fn set_progress(&mut self, progress: TaskbarProgress) -> Result<(), DesktopShellError> {
        if self.destroyed {
            return Err(DesktopShellError::Destroyed);
        }
        match progress {
            TaskbarProgress::Normal(v) | TaskbarProgress::Paused(v) | TaskbarProgress::Error(v)
                if !v.is_finite() || !(0.0..=1.0).contains(&v) =>
            {
                return Err(DesktopShellError::InvalidProgress);
            }
            _ => {}
        }
        self.progress = progress;
        Ok(())
    }

    pub fn request_attention(&mut self, kind: AttentionKind) -> Result<(), DesktopShellError> {
        if self.destroyed {
            return Err(DesktopShellError::Destroyed);
        }
        self.attention = Some(kind);
        Ok(())
    }

    pub fn cancel_attention(&mut self) {
        self.attention = None;
    }

    pub fn create_tray_item(&mut self, spec: TrayItemSpec) -> Result<(), DesktopShellError> {
        if self.destroyed {
            return Err(DesktopShellError::Destroyed);
        }
        if spec.id.trim().is_empty() || self.tray_items.contains_key(&spec.id) {
            return Err(DesktopShellError::DuplicateTrayId(spec.id));
        }
        for item in &spec.menu {
            if item.id.trim().is_empty() || item.label.trim().is_empty() {
                return Err(DesktopShellError::InvalidMenuItem(item.id.clone()));
            }
        }
        self.tray_items.insert(spec.id.clone(), spec);
        Ok(())
    }

    pub fn remove_tray_item(&mut self, id: &str) -> Result<(), DesktopShellError> {
        if self.tray_items.remove(id).is_none() {
            return Err(DesktopShellError::UnknownTrayId(id.into()));
        }
        Ok(())
    }

    pub fn on_second_instance(&mut self, argv: Vec<String>) -> Result<(), DesktopShellError> {
        if self.destroyed {
            return Err(DesktopShellError::Destroyed);
        }
        self.second_instance_args.push(argv);
        Ok(())
    }

    pub fn relaunch(&mut self) -> Result<(), DesktopShellError> {
        if self.destroyed {
            return Err(DesktopShellError::Destroyed);
        }
        self.relaunch_requested = true;
        Ok(())
    }

    pub fn tray_count(&self) -> usize {
        self.tray_items.len()
    }

    pub fn second_instance_events(&self) -> &[Vec<String>] {
        &self.second_instance_args
    }

    pub fn autostart_enabled(&self) -> bool {
        self.autostart_enabled
    }

    pub fn relaunch_requested(&self) -> bool {
        self.relaunch_requested
    }

    /// Removes session-owned tray items, clears badges/progress, and cancels attention cleanly.
    pub fn destroy(&mut self) {
        self.destroyed = true;
        self.tray_items.clear();
        self.badge = None;
        self.progress = TaskbarProgress::None;
        self.attention = None;
    }
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "Desktop tray/status items, Dock/taskbar progress & badges, autostart, and single-instance relaunch."
            .into(),
        allowed_profiles: vec![],
        coordinators: vec![CoordinatorDecl {
            name: "single-instance-lock".into(),
            policy: CoordinatorPolicy::ExclusiveLease,
        }],
        shapes: vec![],
        enums: vec![EnumDecl {
            name: "ActivationPolicy".into(),
            members: vec!["regular".into(), "accessory".into()],
            doc: "Desktop app Dock/taskbar activation policy.".into(),
        }],
        slices: vec![SliceDecl {
            name: "core".into(),
            link_unit: "exact_pkg_desktop_shell_core".into(),
            shared_rust_core: Some("exact-pkg-desktop-shell".into()),
            host_services: vec![],
            grants: vec![GrantSpec::Capability {
                name: "desktop.shell".into(),
            }],
            contributions: vec![],
            required_config_keys: vec![],
            doc: "Desktop tray, Dock/taskbar, login-item autostart, and single-instance control."
                .into(),
        }],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: vec![Target::Macos, Target::Windows, Target::Linux],
            targets: vec![
                TargetSupport {
                    target: Target::Macos,
                    supported: true,
                    min_os: None,
                    refusal_reason: None,
                    binding: Some("AppKitStatusItemAndSMAppService".into()),
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                },
                TargetSupport {
                    target: Target::Windows,
                    supported: true,
                    min_os: None,
                    refusal_reason: None,
                    binding: Some("Win32TrayTaskbarListAndStartupTask".into()),
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                },
                TargetSupport {
                    target: Target::Linux,
                    supported: true,
                    min_os: None,
                    refusal_reason: None,
                    binding: Some("StatusNotifierAndXdgBackgroundPortal".into()),
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                },
                TargetSupport {
                    target: Target::Ios,
                    supported: false,
                    min_os: None,
                    refusal_reason: Some("Desktop shell primitives are unavailable on iOS.".into()),
                    binding: None,
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                },
                TargetSupport {
                    target: Target::Tvos,
                    supported: false,
                    min_os: None,
                    refusal_reason: Some("Desktop shell primitives are unavailable on tvOS.".into()),
                    binding: None,
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                },
                TargetSupport {
                    target: Target::Android,
                    supported: false,
                    min_os: None,
                    refusal_reason: Some("Desktop shell primitives are unavailable on Android.".into()),
                    binding: None,
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                },
                TargetSupport {
                    target: Target::Web,
                    supported: false,
                    min_os: None,
                    refusal_reason: Some("Desktop shell primitives are unavailable in browsers.".into()),
                    binding: None,
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                },
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![
            OperationDecl {
                name: "setActivationPolicy".into(),
                slice: "core".into(),
                affinity: ExecutionAffinity::Main,
                sync_from_owner: false,
                args: vec![FieldDecl {
                    name: "policy".into(),
                    ty: TypeRef::Named {
                        name: "ActivationPolicy".into(),
                    },
                    optional: false,
                    doc: "Target activation policy.".into(),
                }],
                result: TypeRef::Unit,
                errors: vec![],
                resources: vec![],
                coordinators: vec![],
                contention: ContentionPolicy::Queue,
                retain_lease_across_callbacks: false,
                callbacks: vec![],
                durable: None,
                grants: vec![GrantSpec::Capability {
                    name: "desktop.shell".into(),
                }],
                requires_user_activation: false,
                requires_foreground: false,
                doc: "Switch desktop app between regular and menu-bar accessory policy.".into(),
            },
            OperationDecl {
                name: "relaunch".into(),
                slice: "core".into(),
                affinity: ExecutionAffinity::Main,
                sync_from_owner: false,
                args: vec![],
                result: TypeRef::Unit,
                errors: vec![],
                resources: vec![],
                coordinators: vec!["single-instance-lock".into()],
                contention: ContentionPolicy::Busy,
                retain_lease_across_callbacks: false,
                callbacks: vec![],
                durable: None,
                grants: vec![GrantSpec::Capability {
                    name: "desktop.shell".into(),
                }],
                requires_user_activation: false,
                requires_foreground: false,
                doc: "Schedule a clean relaunch of the desktop app.".into(),
            },
        ],
        published_values: vec![],
        streams: vec![StreamDecl {
            name: "secondInstance".into(),
            slice: "core".into(),
            item: TypeRef::List {
                item: Box::new(TypeRef::String {
                    max_bytes: Some(1024),
                }),
                max_len: Some(64),
            },
            contract: StreamContract::Lossless { capacity: 32 },
            grants: vec![GrantSpec::Capability {
                name: "desktop.shell".into(),
            }],
            doc: "Delivered argv vectors when a second desktop launch forwards to the primary instance."
                .into(),
        }],
        views: vec![],
        activation_roots: vec![],
    }
}

#[derive(Clone, Default)]
pub struct DesktopShellReducer;

impl L1Reducer for DesktopShellReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: json!({ "policy": "regular", "relaunched": false }),
            durable: json!({ "autostart": false }),
        }
    }

    fn step(
        &self,
        state: &ReducerState,
        input: &ReducerInput,
        _env: &StepEnv,
    ) -> (ReducerState, Vec<ReducerEffect>) {
        let mut next = state.clone();
        match input {
            ReducerInput::Call {
                request_id,
                operation,
                args,
            } if operation == "setActivationPolicy" => {
                if let Some(p) = args.get("policy") {
                    next.session["policy"] = p.clone();
                }
                (
                    next,
                    vec![ReducerEffect::Reply {
                        request_id: *request_id,
                        result: Ok(Json::Null),
                    }],
                )
            }
            ReducerInput::Call {
                request_id,
                operation,
                ..
            } if operation == "relaunch" => {
                next.session["relaunched"] = json!(true);
                (
                    next,
                    vec![ReducerEffect::Reply {
                        request_id: *request_id,
                        result: Ok(Json::Null),
                    }],
                )
            }
            _ => (next, vec![]),
        }
    }
}
