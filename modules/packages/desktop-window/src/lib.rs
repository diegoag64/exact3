//! `@exact/desktop-window`: Cross-desktop multi-window geometry, displays, chrome,
//! materials, and click-through with strict app-scoped defaults and privileged
//! system-query separation (LLP 1172.008.000 §3.4, LLP 1172.017 E2/E11).
//!
//! Default window enumeration and mutation see ONLY Exact windows owned by the calling
//! `app_id`. System-wide queries (`getWindowAtPoint`, `getFrontmostWindow`) require
//! `desktop.window.system` and are ALWAYS refused to embedded guests.
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_door::SessionGrants;
use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};
use std::collections::BTreeMap;

pub const PACKAGE_ID: &str = "@exact/desktop-window";
pub const GRANT_SYSTEM_QUERY: &str = "desktop.window.system";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SessionRole {
    StandaloneHost,
    EmbeddedGuest,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct WindowHandle {
    pub app_window_id: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    pub fn contains_point(self, px: i32, py: i32) -> bool {
        px >= self.x
            && py >= self.y
            && px < self.x.saturating_add(self.width as i32)
            && py < self.y.saturating_add(self.height as i32)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WindowKind {
    Standard,
    Panel,
    Overlay,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TitlebarStyle {
    Standard,
    Hidden,
    Overlay,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WindowMaterial {
    None,
    Sidebar,
    Hud,
    Glass,
    Mica,
    Acrylic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SpaceBehavior {
    Current,
    All,
    FullScreenAuxiliary,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplayInfo {
    pub display_id: String,
    pub bounds: Rect,
    pub refresh_hz: u32,
    pub rotation_deg: u16,
    pub color_gamut: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowConstraints {
    pub min_width: u32,
    pub min_height: u32,
    pub max_width: Option<u32>,
    pub max_height: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesktopWindowRecord {
    pub handle: WindowHandle,
    pub owner_app_id: String,
    pub kind: WindowKind,
    pub titlebar: TitlebarStyle,
    pub material: WindowMaterial,
    pub spaces: SpaceBehavior,
    pub bounds: Rect,
    pub constraints: WindowConstraints,
    pub opacity_percent: u8,
    pub click_through: bool,
    pub focused: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowChromeOptions {
    pub titlebar: TitlebarStyle,
    pub material: WindowMaterial,
    pub spaces: SpaceBehavior,
    pub opacity_percent: u8,
    pub click_through: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DesktopWindowError {
    WindowNotOwned { handle: WindowHandle },
    SystemGrantRequired,
    EmbeddedGuestRefused,
    InvalidOpacity,
}

/// Process-scoped desktop window coordinator enforcing strict per-app ownership isolation
/// and rejecting privileged system-wide queries from embedded guests.
#[derive(Default)]
pub struct DesktopWindowManager {
    next_id: u64,
    windows: BTreeMap<WindowHandle, DesktopWindowRecord>,
    displays: Vec<DisplayInfo>,
    z_order_top_first: Vec<WindowHandle>,
}

impl DesktopWindowManager {
    pub fn set_displays(&mut self, displays: Vec<DisplayInfo>) {
        self.displays = displays;
    }

    pub fn displays(&self) -> &[DisplayInfo] {
        &self.displays
    }

    pub fn open_window(
        &mut self,
        owner_app_id: impl Into<String>,
        kind: WindowKind,
        bounds: Rect,
    ) -> WindowHandle {
        self.next_id += 1;
        let handle = WindowHandle {
            app_window_id: self.next_id,
        };
        let rec = DesktopWindowRecord {
            handle,
            owner_app_id: owner_app_id.into(),
            kind,
            titlebar: TitlebarStyle::Standard,
            material: WindowMaterial::None,
            spaces: SpaceBehavior::Current,
            bounds,
            constraints: WindowConstraints {
                min_width: 100,
                min_height: 80,
                max_width: None,
                max_height: None,
            },
            opacity_percent: 100,
            click_through: false,
            focused: false,
        };
        self.windows.insert(handle, rec);
        self.z_order_top_first.insert(0, handle);
        handle
    }

    /// App-scoped default enumeration: returns ONLY windows belonging to `caller_app_id`.
    pub fn list_own_windows(&self, caller_app_id: &str) -> Vec<&DesktopWindowRecord> {
        self.windows
            .values()
            .filter(|w| w.owner_app_id == caller_app_id)
            .collect()
    }

    fn own_mut(
        &mut self,
        caller_app_id: &str,
        handle: WindowHandle,
    ) -> Result<&mut DesktopWindowRecord, DesktopWindowError> {
        match self.windows.get_mut(&handle) {
            Some(w) if w.owner_app_id == caller_app_id => Ok(w),
            _ => Err(DesktopWindowError::WindowNotOwned { handle }),
        }
    }

    pub fn set_bounds(
        &mut self,
        caller_app_id: &str,
        handle: WindowHandle,
        mut rect: Rect,
    ) -> Result<Rect, DesktopWindowError> {
        let w = self.own_mut(caller_app_id, handle)?;
        rect.width = rect.width.max(w.constraints.min_width);
        rect.height = rect.height.max(w.constraints.min_height);
        if let Some(mw) = w.constraints.max_width {
            rect.width = rect.width.min(mw);
        }
        if let Some(mh) = w.constraints.max_height {
            rect.height = rect.height.min(mh);
        }
        w.bounds = rect;
        Ok(rect)
    }

    pub fn set_chrome(
        &mut self,
        caller_app_id: &str,
        handle: WindowHandle,
        chrome: WindowChromeOptions,
    ) -> Result<(), DesktopWindowError> {
        if chrome.opacity_percent > 100 {
            return Err(DesktopWindowError::InvalidOpacity);
        }
        let w = self.own_mut(caller_app_id, handle)?;
        w.titlebar = chrome.titlebar;
        w.material = chrome.material;
        w.spaces = chrome.spaces;
        w.opacity_percent = chrome.opacity_percent;
        w.click_through = chrome.click_through;
        Ok(())
    }

    fn require_system_privilege(
        role: SessionRole,
        grants: &SessionGrants,
    ) -> Result<(), DesktopWindowError> {
        if role == SessionRole::EmbeddedGuest {
            return Err(DesktopWindowError::EmbeddedGuestRefused);
        }
        if !grants.capabilities.contains(GRANT_SYSTEM_QUERY) {
            return Err(DesktopWindowError::SystemGrantRequired);
        }
        Ok(())
    }

    /// Privileged system-wide hit-test (`getWindowAtPoint`): requires `desktop.window.system`
    /// AND refuses embedded guests unconditionally (LLP 1172.008.000 §3.4).
    pub fn get_window_at_point(
        &self,
        role: SessionRole,
        grants: &SessionGrants,
        x: i32,
        y: i32,
    ) -> Result<Option<WindowHandle>, DesktopWindowError> {
        Self::require_system_privilege(role, grants)?;
        Ok(self.z_order_top_first.iter().copied().find(|h| {
            self.windows
                .get(h)
                .is_some_and(|w| !w.click_through && w.bounds.contains_point(x, y))
        }))
    }

    /// Privileged system-wide frontmost query (`getFrontmostWindow`).
    pub fn get_frontmost_window(
        &self,
        role: SessionRole,
        grants: &SessionGrants,
    ) -> Result<Option<WindowHandle>, DesktopWindowError> {
        Self::require_system_privilege(role, grants)?;
        Ok(self.z_order_top_first.first().copied())
    }

    /// Destroys all windows belonging strictly to `caller_app_id`.
    pub fn destroy_app_windows(&mut self, caller_app_id: &str) {
        self.windows.retain(|_, w| w.owner_app_id != caller_app_id);
        self.z_order_top_first
            .retain(|h| self.windows.contains_key(h));
    }
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "App-scoped desktop multi-window management, displays, chrome, and privileged system queries."
            .into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![ShapeDecl {
            name: "WindowBounds".into(),
            fields: vec![
                FieldDecl {
                    name: "x".into(),
                    ty: TypeRef::Int {
                        min: None,
                        max: None,
                    },
                    optional: false,
                    doc: "Window origin X.".into(),
                },
                FieldDecl {
                    name: "y".into(),
                    ty: TypeRef::Int {
                        min: None,
                        max: None,
                    },
                    optional: false,
                    doc: "Window origin Y.".into(),
                },
                FieldDecl {
                    name: "width".into(),
                    ty: TypeRef::Int {
                        min: Some(1),
                        max: None,
                    },
                    optional: false,
                    doc: "Window width in logical points.".into(),
                },
                FieldDecl {
                    name: "height".into(),
                    ty: TypeRef::Int {
                        min: Some(1),
                        max: None,
                    },
                    optional: false,
                    doc: "Window height in logical points.".into(),
                },
            ],
            doc: "Desktop window frame rectangle.".into(),
        }],
        enums: vec![],
        slices: vec![
            SliceDecl {
                name: "app".into(),
                link_unit: "exact_pkg_desktop_window_app".into(),
                shared_rust_core: Some("exact-pkg-desktop-window".into()),
                host_services: vec![],
                grants: vec![],
                contributions: vec![],
                required_config_keys: vec![],
                doc: "App-scoped multi-window geometry, displays, chrome, and materials.".into(),
            },
            SliceDecl {
                name: "system".into(),
                link_unit: "exact_pkg_desktop_window_system".into(),
                shared_rust_core: Some("exact-pkg-desktop-window".into()),
                host_services: vec![],
                grants: vec![GrantSpec::Capability {
                    name: GRANT_SYSTEM_QUERY.into(),
                }],
                contributions: vec![],
                required_config_keys: vec![],
                doc: "Privileged system-wide window hit-testing and frontmost queries.".into(),
            },
        ],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: vec![Target::Macos, Target::Windows, Target::Linux],
            targets: vec![
                TargetSupport {
                    target: Target::Macos,
                    supported: true,
                    min_os: None,
                    refusal_reason: None,
                    binding: Some("AppKitWindows".into()),
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                },
                TargetSupport {
                    target: Target::Windows,
                    supported: true,
                    min_os: None,
                    refusal_reason: None,
                    binding: Some("Win32DwmWindows".into()),
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                },
                TargetSupport {
                    target: Target::Linux,
                    supported: true,
                    min_os: None,
                    refusal_reason: None,
                    binding: Some("WaylandLayerAndX11Windows".into()),
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                },
                TargetSupport {
                    target: Target::Ios,
                    supported: false,
                    min_os: None,
                    refusal_reason: Some("Desktop windowing is unavailable on iOS.".into()),
                    binding: None,
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                },
                TargetSupport {
                    target: Target::Tvos,
                    supported: false,
                    min_os: None,
                    refusal_reason: Some("Desktop windowing is unavailable on tvOS.".into()),
                    binding: None,
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                },
                TargetSupport {
                    target: Target::Android,
                    supported: false,
                    min_os: None,
                    refusal_reason: Some("Desktop windowing is unavailable on Android.".into()),
                    binding: None,
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                },
                TargetSupport {
                    target: Target::Web,
                    supported: false,
                    min_os: None,
                    refusal_reason: Some("Desktop windowing is unavailable in browsers.".into()),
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
                name: "list".into(),
                slice: "app".into(),
                affinity: ExecutionAffinity::Main,
                sync_from_owner: false,
                args: vec![],
                result: TypeRef::List {
                    item: Box::new(TypeRef::Named {
                        name: "WindowBounds".into(),
                    }),
                    max_len: Some(64),
                },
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
                doc: "Enumerate windows belonging solely to the calling app handle.".into(),
            },
            OperationDecl {
                name: "getWindowAtPoint".into(),
                slice: "system".into(),
                affinity: ExecutionAffinity::Main,
                sync_from_owner: false,
                args: vec![
                    FieldDecl {
                        name: "x".into(),
                        ty: TypeRef::Int {
                            min: None,
                            max: None,
                        },
                        optional: false,
                        doc: "Global screen X.".into(),
                    },
                    FieldDecl {
                        name: "y".into(),
                        ty: TypeRef::Int {
                            min: None,
                            max: None,
                        },
                        optional: false,
                        doc: "Global screen Y.".into(),
                    },
                ],
                result: TypeRef::Option {
                    inner: Box::new(TypeRef::Int {
                        min: Some(1),
                        max: None,
                    }),
                },
                errors: vec!["SystemGrantRequired".into(), "EmbeddedGuestRefused".into()],
                resources: vec![],
                coordinators: vec![],
                contention: ContentionPolicy::Queue,
                retain_lease_across_callbacks: false,
                callbacks: vec![],
                durable: None,
                grants: vec![GrantSpec::Capability {
                    name: GRANT_SYSTEM_QUERY.into(),
                }],
                requires_user_activation: false,
                requires_foreground: false,
                doc: "Query top desktop window at a screen point (standalone privileged only)."
                    .into(),
            },
        ],
        published_values: vec![],
        streams: vec![],
        views: vec![],
        activation_roots: vec![],
    }
}

#[derive(Clone, Default)]
pub struct DesktopWindowReducer;

impl L1Reducer for DesktopWindowReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: json!({ "windows": [{ "x": 0, "y": 0, "width": 1280, "height": 800 }] }),
            durable: json!({}),
        }
    }

    fn step(
        &self,
        state: &ReducerState,
        input: &ReducerInput,
        _env: &StepEnv,
    ) -> (ReducerState, Vec<ReducerEffect>) {
        let next = state.clone();
        match input {
            ReducerInput::Call {
                request_id,
                operation,
                ..
            } if operation == "list" => (
                next,
                vec![ReducerEffect::Reply {
                    request_id: *request_id,
                    result: Ok(state.session["windows"].clone()),
                }],
            ),
            ReducerInput::Call {
                request_id,
                operation,
                ..
            } if operation == "getWindowAtPoint" => (
                next,
                vec![ReducerEffect::Reply {
                    request_id: *request_id,
                    result: Ok(Json::Null),
                }],
            ),
            _ => (next, vec![]),
        }
    }
}
