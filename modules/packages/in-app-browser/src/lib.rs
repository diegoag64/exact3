//! `@exact/in-app-browser`: Separate system-browser sheet trust boundary
//! (`SFSafariViewController`, Android `CustomTabsSession` with `warmup`/`mayLaunchUrl`
//! and guarded `initialActivityHeightPx`, Windows `ShellExecuteW`, Linux XDG OpenURI)
//! sharing system cookies and exposing zero DOM (LLP 1172.008.000 §3.1).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};
use std::collections::BTreeSet;

pub const PACKAGE_ID: &str = "@exact/in-app-browser";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserOptions {
    pub toolbar_color_hex: Option<String>,
    pub initial_activity_height_px: Option<u32>,
    pub prefers_ephemeral: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InAppBrowserError {
    Destroyed,
    UnsafeUrl(String),
    InvalidToolbarColor(String),
    InvalidActivityHeight(u32),
    AlreadyPresented,
    PresentationFailed(String),
}

pub fn validate_http_url(url: &str) -> Result<(), InAppBrowserError> {
    let lc = url.to_ascii_lowercase();
    if !(lc.starts_with("https://") || lc.starts_with("http://")) {
        return Err(InAppBrowserError::UnsafeUrl(url.into()));
    }
    Ok(())
}

pub fn validate_options(opts: &BrowserOptions) -> Result<(), InAppBrowserError> {
    if let Some(hex) = &opts.toolbar_color_hex {
        let valid = hex.starts_with('#')
            && (hex.len() == 7 || hex.len() == 9)
            && hex[1..].bytes().all(|b| b.is_ascii_hexdigit());
        if !valid {
            return Err(InAppBrowserError::InvalidToolbarColor(hex.clone()));
        }
    }
    if let Some(h) = opts.initial_activity_height_px {
        if !(200..=4096).contains(&h) {
            return Err(InAppBrowserError::InvalidActivityHeight(h));
        }
    }
    Ok(())
}

/// Session-scoped system browser controller supporting Android `CustomTabsSession`
/// `warmup` / `mayLaunchUrl` and guarded `present()` failure recovery (LLP 1172.008.000 §3.1).
#[derive(Default)]
pub struct InAppBrowserSession {
    destroyed: bool,
    warmed_up: bool,
    prelaunched_urls: BTreeSet<String>,
    presented: bool,
    dismissed_callbacks: u64,
}

impl InAppBrowserSession {
    pub fn warmup(&mut self) -> Result<(), InAppBrowserError> {
        if self.destroyed {
            return Err(InAppBrowserError::Destroyed);
        }
        self.warmed_up = true;
        Ok(())
    }

    pub fn may_launch_url(&mut self, url: &str) -> Result<(), InAppBrowserError> {
        if self.destroyed {
            return Err(InAppBrowserError::Destroyed);
        }
        validate_http_url(url)?;
        self.prelaunched_urls.insert(url.into());
        Ok(())
    }

    /// Guards `present()` so an OS presentation failure leaves session state recoverable
    /// instead of permanently stuck in `presented = true`.
    pub fn present<F>(
        &mut self,
        url: &str,
        opts: &BrowserOptions,
        present_fn: F,
    ) -> Result<(), InAppBrowserError>
    where
        F: FnOnce(&str, &BrowserOptions) -> Result<(), String>,
    {
        if self.destroyed {
            return Err(InAppBrowserError::Destroyed);
        }
        if self.presented {
            return Err(InAppBrowserError::AlreadyPresented);
        }
        validate_http_url(url)?;
        validate_options(opts)?;
        self.presented = true;
        if let Err(msg) = present_fn(url, opts) {
            self.presented = false;
            return Err(InAppBrowserError::PresentationFailed(msg));
        }
        Ok(())
    }

    pub fn on_dismissed(&mut self) {
        if self.presented {
            self.presented = false;
            self.dismissed_callbacks += 1;
        }
    }

    pub fn is_presented(&self) -> bool {
        self.presented
    }

    pub fn dismissed_count(&self) -> u64 {
        self.dismissed_callbacks
    }

    pub fn destroy(&mut self) {
        self.destroyed = true;
        self.presented = false;
        self.prelaunched_urls.clear();
    }
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "System browser sheet sharing system cookies without exposing DOM access.".into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![],
        enums: vec![],
        slices: vec![SliceDecl {
            name: "core".into(),
            link_unit: "exact_pkg_in_app_browser_core".into(),
            shared_rust_core: Some("exact-pkg-in-app-browser".into()),
            host_services: vec![],
            grants: vec![],
            contributions: vec![],
            required_config_keys: vec![],
            doc: "System browser sheet presentation, warmup, and dismissal callback.".into(),
        }],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: vec![
                Target::Ios,
                Target::Macos,
                Target::Android,
                Target::Windows,
                Target::Linux,
                Target::Web,
            ],
            targets: vec![
                TargetSupport {
                    target: Target::Ios,
                    supported: true,
                    min_os: None,
                    refusal_reason: None,
                    binding: Some("SFSafariViewController".into()),
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                },
                TargetSupport {
                    target: Target::Macos,
                    supported: true,
                    min_os: None,
                    refusal_reason: None,
                    binding: Some("NSWorkspaceOpenBrowser".into()),
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                },
                TargetSupport {
                    target: Target::Android,
                    supported: true,
                    min_os: None,
                    refusal_reason: None,
                    binding: Some("CustomTabsSession".into()),
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                },
                TargetSupport {
                    target: Target::Windows,
                    supported: true,
                    min_os: None,
                    refusal_reason: None,
                    binding: Some("ShellExecuteW".into()),
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                },
                TargetSupport {
                    target: Target::Linux,
                    supported: true,
                    min_os: None,
                    refusal_reason: None,
                    binding: Some("XdgOpenUriPortal".into()),
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                },
                TargetSupport {
                    target: Target::Web,
                    supported: true,
                    min_os: None,
                    refusal_reason: None,
                    binding: Some("WindowOpenTab".into()),
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                },
                TargetSupport {
                    target: Target::Tvos,
                    supported: false,
                    min_os: None,
                    refusal_reason: Some("tvOS has no system web browser.".into()),
                    binding: None,
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                },
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![OperationDecl {
            name: "open".into(),
            slice: "core".into(),
            affinity: ExecutionAffinity::Main,
            sync_from_owner: false,
            args: vec![FieldDecl {
                name: "url".into(),
                ty: TypeRef::String {
                    max_bytes: Some(4096),
                },
                optional: false,
                doc: "HTTPS or HTTP URL to present in the system browser sheet.".into(),
            }],
            result: TypeRef::Unit,
            errors: vec!["UnsafeUrl".into(), "PresentationFailed".into()],
            resources: vec![ResourceKey::new(PACKAGE_ID, "browser-sheet")],
            coordinators: vec![],
            contention: ContentionPolicy::Busy,
            retain_lease_across_callbacks: false,
            callbacks: vec![],
            durable: None,
            grants: vec![],
            requires_user_activation: true,
            requires_foreground: true,
            doc: "Present URL in system browser sheet.".into(),
        }],
        published_values: vec![],
        streams: vec![],
        views: vec![],
        activation_roots: vec![],
    }
}

#[derive(Clone, Default)]
pub struct InAppBrowserReducer;

impl L1Reducer for InAppBrowserReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: json!({ "opened": [] }),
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
            if operation == "open" {
                if let Some(arr) = next.session["opened"].as_array_mut() {
                    if let Some(url) = args.get("url") {
                        arr.push(url.clone());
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
