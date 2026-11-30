//! `@exact/webview-automation`: Privilege-separated (`browser.automation` grant) BiDi
//! automation layer calling `@exact/webview`'s typed host trait directly — zero `dlopen`,
//! zero magic-byte framing, zero `removeAllUserScripts()` interference (LLP 1172.008.000 §3.1).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_door::SessionGrants;
use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use exact_pkg_webview::WebViewHandle;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};

pub const PACKAGE_ID: &str = "@exact/webview-automation";
pub const GRANT_AUTOMATION: &str = "browser.automation";

/// All 9 typed BiDi operations supported across macOS, iOS, Android (and post-1185.003 E1 desktop).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "kebab-case")]
pub enum BiDiCommand {
    Navigate { url: String },
    Evaluate { expression: String },
    QuerySelector { selector: String },
    Click { selector: String },
    TypeText { selector: String, text: String },
    Screenshot,
    GetCookies,
    SetNetworkIntercept { pattern: String, enabled: bool },
    ReadConsoleLogs,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AutomationError {
    GrantDenied,
    UnknownHandle(WebViewHandle),
    EmptySelector,
    InvalidExpression,
}

/// Typed host trait implemented directly by `@exact/webview` host backends (zero `dlopen`).
pub trait WebViewAutomationHost {
    fn execute_bidi(
        &mut self,
        handle: WebViewHandle,
        command: BiDiCommand,
    ) -> Result<Json, AutomationError>;
}

/// Privilege-checked automation dispatcher enforcing `browser.automation` before calling host trait.
pub fn dispatch_bidi<H: WebViewAutomationHost>(
    host: &mut H,
    grants: &SessionGrants,
    handle: WebViewHandle,
    command: BiDiCommand,
) -> Result<Json, AutomationError> {
    if !grants.capabilities.contains(GRANT_AUTOMATION) {
        return Err(AutomationError::GrantDenied);
    }
    match &command {
        BiDiCommand::QuerySelector { selector }
        | BiDiCommand::Click { selector }
        | BiDiCommand::TypeText { selector, .. }
            if selector.trim().is_empty() =>
        {
            return Err(AutomationError::EmptySelector);
        }
        BiDiCommand::Evaluate { expression } if expression.trim().is_empty() => {
            return Err(AutomationError::InvalidExpression);
        }
        _ => {}
    }
    host.execute_bidi(handle, command)
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "Privilege-separated BiDi automation over @exact/webview's typed host trait.".into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![],
        enums: vec![],
        slices: vec![SliceDecl {
            name: "bidi".into(),
            link_unit: "exact_pkg_webview_automation_bidi".into(),
            shared_rust_core: Some("exact-pkg-webview-automation".into()),
            host_services: vec![],
            grants: vec![GrantSpec::Capability {
                name: GRANT_AUTOMATION.into(),
            }],
            contributions: vec![],
            required_config_keys: vec![],
            doc: "All 9 typed BiDi WebView automation operations.".into(),
        }],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: vec![Target::Ios, Target::Macos, Target::Android],
            targets: vec![
                supported(Target::Ios, "WKWebViewTypedBiDi"),
                supported(Target::Macos, "WKWebViewTypedBiDi"),
                supported(Target::Android, "AndroidXWebViewBiDi"),
                refused(
                    Target::Windows,
                    "Gated with @exact/webview on LLP 1185.003 E1.",
                ),
                refused(
                    Target::Linux,
                    "Gated with @exact/webview on LLP 1185.003 E1.",
                ),
                refused(
                    Target::Web,
                    "Cross-origin iframe automation is unavailable in browsers.",
                ),
                refused(Target::Tvos, "WKWebView is unavailable on tvOS."),
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![OperationDecl {
            name: "evaluate".into(),
            slice: "bidi".into(),
            affinity: ExecutionAffinity::Main,
            sync_from_owner: false,
            args: vec![FieldDecl {
                name: "expression".into(),
                ty: TypeRef::String {
                    max_bytes: Some(32768),
                },
                optional: false,
                doc: "JavaScript expression to evaluate in isolated BiDi world.".into(),
            }],
            result: TypeRef::String {
                max_bytes: Some(65536),
            },
            errors: vec!["GrantDenied".into(), "InvalidExpression".into()],
            resources: vec![],
            coordinators: vec![],
            contention: ContentionPolicy::Queue,
            retain_lease_across_callbacks: false,
            callbacks: vec![],
            durable: None,
            grants: vec![GrantSpec::Capability {
                name: GRANT_AUTOMATION.into(),
            }],
            requires_user_activation: false,
            requires_foreground: false,
            doc: "Evaluate an expression inside an owned WebView handle.".into(),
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
pub struct WebViewAutomationReducer;

impl L1Reducer for WebViewAutomationReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: json!({ "evalCount": 0 }),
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
            ..
        } = input
        {
            if operation == "evaluate" {
                let c = next.session["evalCount"].as_u64().unwrap_or(0) + 1;
                next.session["evalCount"] = json!(c);
                return (
                    next,
                    vec![ReducerEffect::Reply {
                        request_id: *request_id,
                        result: Ok(json!("ok")),
                    }],
                );
            }
        }
        (next, vec![])
    }
}
