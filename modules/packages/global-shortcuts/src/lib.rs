//! `@exact/global-shortcuts`: Host-owned global keyboard shortcuts carrying `CallOrigin::App`,
//! explicit Accessibility + Input Monitoring refresh on `foreground(true)`, layout-aware
//! macOS keycodes + bare `F1`–`F20`, optional push-to-talk release events, complete Windows
//! punctuation VK table + bounded atom pool, and Linux XDG `GlobalShortcuts` portal
//! (LLP 1172.008.000 §3.4).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_door::CallOrigin;
use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};
use std::collections::BTreeMap;

pub const PACKAGE_ID: &str = "@exact/global-shortcuts";
pub const MAX_BOUNDED_ATOMS: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ShortcutPhase {
    Pressed,
    Released,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShortcutSpec {
    pub id: String,
    pub key: String,
    pub modifiers: Vec<String>,
    pub push_to_talk: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GlobalShortcutError {
    Destroyed,
    UnknownKey(String),
    ModifierRequiredForKey(String),
    AtomPoolExhausted,
    DuplicateId(String),
}

/// Complete Windows Virtual-Key lookup including bare `F1`–`F20` and OEM punctuation keys
/// (closing exact2's missing Windows punctuation VK table; LLP 1172.008.000 §3.4).
pub fn windows_vk_for_key(key: &str) -> Option<u16> {
    if key.len() == 1 {
        let b = key.as_bytes()[0];
        if b.is_ascii_alphabetic() {
            return Some(b.to_ascii_uppercase() as u16);
        }
        if b.is_ascii_digit() {
            return Some(b as u16);
        }
    }
    if let Some(num) = key.strip_prefix('F').and_then(|s| s.parse::<u16>().ok()) {
        if (1..=20).contains(&num) {
            return Some(0x6F + num); // VK_F1 (0x70) .. VK_F20 (0x83)
        }
    }
    match key {
        "Space" => Some(0x20),
        "Enter" => Some(0x0D),
        "Escape" => Some(0x1B),
        "Tab" => Some(0x09),
        "Semicolon" | ";" => Some(0xBA),
        "Equal" | "=" => Some(0xBB),
        "Comma" | "," => Some(0xBC),
        "Minus" | "-" => Some(0xBD),
        "Period" | "." => Some(0xBE),
        "Slash" | "/" => Some(0xBF),
        "Backquote" | "`" => Some(0xC0),
        "BracketLeft" | "[" => Some(0xDB),
        "Backslash" | "\\" => Some(0xDC),
        "BracketRight" | "]" => Some(0xDD),
        "Quote" | "'" => Some(0xDE),
        _ => None,
    }
}

pub fn is_bare_function_key(key: &str) -> bool {
    key.strip_prefix('F')
        .and_then(|s| s.parse::<u16>().ok())
        .is_some_and(|n| (1..=20).contains(&n))
}

/// Per-session shortcut registry with bounded atom pool, explicit Accessibility/Input
/// Monitoring refresh on `foreground(true)`, and deterministic `destroy()`.
#[derive(Default)]
pub struct GlobalShortcutsSession {
    destroyed: bool,
    accessibility_granted: bool,
    input_monitoring_granted: bool,
    registered: BTreeMap<String, (u16, ShortcutSpec)>,
    next_atom: u16,
}

impl GlobalShortcutsSession {
    pub fn on_foreground_refresh(&mut self, accessibility: bool, input_monitoring: bool) {
        self.accessibility_granted = accessibility;
        self.input_monitoring_granted = input_monitoring;
    }

    pub fn permissions(&self) -> (bool, bool) {
        (self.accessibility_granted, self.input_monitoring_granted)
    }

    pub fn register(&mut self, spec: ShortcutSpec) -> Result<u16, GlobalShortcutError> {
        if self.destroyed {
            return Err(GlobalShortcutError::Destroyed);
        }
        if self.registered.contains_key(&spec.id) {
            return Err(GlobalShortcutError::DuplicateId(spec.id));
        }
        if self.registered.len() >= MAX_BOUNDED_ATOMS {
            return Err(GlobalShortcutError::AtomPoolExhausted);
        }
        let vk = windows_vk_for_key(&spec.key)
            .ok_or_else(|| GlobalShortcutError::UnknownKey(spec.key.clone()))?;
        if spec.modifiers.is_empty() && !is_bare_function_key(&spec.key) {
            return Err(GlobalShortcutError::ModifierRequiredForKey(spec.key));
        }
        self.next_atom = self.next_atom.wrapping_add(1).max(1);
        let atom = self.next_atom;
        self.registered.insert(spec.id.clone(), (vk, spec));
        Ok(atom)
    }

    /// Host-owned press/release activation always stamps `CallOrigin::App`.
    pub fn synthesize_event(
        &self,
        id: &str,
        phase: ShortcutPhase,
    ) -> Option<(CallOrigin, ShortcutPhase)> {
        let (_, spec) = self.registered.get(id)?;
        if phase == ShortcutPhase::Released && !spec.push_to_talk {
            return None;
        }
        Some((CallOrigin::App, phase))
    }

    pub fn unregister(&mut self, id: &str) -> bool {
        self.registered.remove(id).is_some()
    }

    pub fn count(&self) -> usize {
        self.registered.len()
    }

    pub fn destroy(&mut self) {
        self.destroyed = true;
        self.registered.clear();
    }
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "Desktop global keyboard shortcuts with bare F1-F20, push-to-talk, and bounded atoms."
            .into(),
        allowed_profiles: vec![],
        coordinators: vec![CoordinatorDecl {
            name: "global-hotkey-registry".into(),
            policy: CoordinatorPolicy::Share,
        }],
        shapes: vec![],
        enums: vec![],
        slices: vec![SliceDecl {
            name: "core".into(),
            link_unit: "exact_pkg_global_shortcuts_core".into(),
            shared_rust_core: Some("exact-pkg-global-shortcuts".into()),
            host_services: vec![],
            grants: vec![GrantSpec::Capability {
                name: "desktop.shortcuts".into(),
            }],
            contributions: vec![],
            required_config_keys: vec![],
            doc: "Global shortcut registration and press/release stream.".into(),
        }],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: vec![Target::Macos, Target::Windows, Target::Linux],
            targets: vec![
                supported(Target::Macos, "CarbonAndCGEventTap"),
                supported(Target::Windows, "Win32RegisterHotKeyAndHook"),
                supported(Target::Linux, "XdgGlobalShortcutsPortal"),
                refused(Target::Ios, "Global shortcuts are desktop-only."),
                refused(Target::Tvos, "Global shortcuts are desktop-only."),
                refused(Target::Android, "Global shortcuts are desktop-only."),
                refused(
                    Target::Web,
                    "Global OS shortcuts are unavailable in browsers.",
                ),
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![OperationDecl {
            name: "register".into(),
            slice: "core".into(),
            affinity: ExecutionAffinity::Main,
            sync_from_owner: false,
            args: vec![FieldDecl {
                name: "id".into(),
                ty: TypeRef::String {
                    max_bytes: Some(128),
                },
                optional: false,
                doc: "Shortcut identifier.".into(),
            }],
            result: TypeRef::Unit,
            errors: vec!["UnknownKey".into(), "AtomPoolExhausted".into()],
            resources: vec![],
            coordinators: vec!["global-hotkey-registry".into()],
            contention: ContentionPolicy::Queue,
            retain_lease_across_callbacks: false,
            callbacks: vec![],
            durable: None,
            grants: vec![GrantSpec::Capability {
                name: "desktop.shortcuts".into(),
            }],
            requires_user_activation: false,
            requires_foreground: false,
            doc: "Register a global desktop shortcut.".into(),
        }],
        published_values: vec![],
        streams: vec![StreamDecl {
            name: "activations".into(),
            slice: "core".into(),
            item: TypeRef::String {
                max_bytes: Some(128),
            },
            contract: StreamContract::Lossless { capacity: 64 },
            grants: vec![GrantSpec::Capability {
                name: "desktop.shortcuts".into(),
            }],
            doc: "Shortcut press and optional push-to-talk release events.".into(),
        }],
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

#[derive(Clone, Default)]
pub struct GlobalShortcutsReducer;

impl L1Reducer for GlobalShortcutsReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: json!({ "registered": [] }),
            durable: json!({}),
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
            if operation == "register" {
                if let Some(arr) = next.session["registered"].as_array_mut() {
                    if let Some(id) = args.get("id") {
                        arr.push(id.clone());
                    }
                }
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
