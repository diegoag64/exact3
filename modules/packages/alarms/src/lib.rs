//! `@exact/alarms`: Exact alarm scheduling without Android foreground-service crashes,
//! double-boot re-arming, or state mutation on `alarmStatus()` queries
//! (LLP 1172.008.000 §2, §3.7).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};
use std::collections::BTreeMap;

pub const PACKAGE_ID: &str = "@exact/alarms";
pub const MAX_ALARMS: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlarmSpec {
    pub id: String,
    pub fire_at_ms: u64,
    pub label: String,
    pub allow_while_idle: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AlarmPermission {
    Granted,
    NeedsExactAlarmSetting,
    Denied,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AlarmError {
    EmptyId,
    InvalidFireTime,
    QuotaExceeded(usize),
    PermissionDenied,
}

/// Validates an alarm request before native AlarmManager / AlarmKit registration.
pub fn validate_alarm(spec: &AlarmSpec, now_ms: u64) -> Result<(), AlarmError> {
    if spec.id.trim().is_empty() || spec.id.len() > 128 {
        return Err(AlarmError::EmptyId);
    }
    if spec.fire_at_ms <= now_ms {
        return Err(AlarmError::InvalidFireTime);
    }
    Ok(())
}

/// Pure-Rust alarm schedule store tracking single-boot re-arm tokens so
/// `BOOT_COMPLETED` and `MY_PACKAGE_REPLACED` never double-arm the same alarm,
/// and `alarm_status()` stays strictly read-only.
#[derive(Clone, Debug, Default)]
pub struct AlarmRegistry {
    alarms: BTreeMap<String, AlarmSpec>,
    last_boot_id: Option<String>,
    permission: Option<AlarmPermission>,
}

impl AlarmRegistry {
    pub fn set_permission(&mut self, permission: AlarmPermission) {
        self.permission = Some(permission);
    }

    /// Strictly read-only status query (never triggers permission prompts or mutates state).
    pub fn alarm_status(&self) -> AlarmPermission {
        self.permission.unwrap_or(AlarmPermission::Granted)
    }

    pub fn schedule(&mut self, spec: AlarmSpec, now_ms: u64) -> Result<(), AlarmError> {
        if self.alarm_status() != AlarmPermission::Granted {
            return Err(AlarmError::PermissionDenied);
        }
        validate_alarm(&spec, now_ms)?;
        if !self.alarms.contains_key(&spec.id) && self.alarms.len() >= MAX_ALARMS {
            return Err(AlarmError::QuotaExceeded(MAX_ALARMS));
        }
        self.alarms.insert(spec.id.clone(), spec);
        Ok(())
    }

    pub fn cancel(&mut self, id: &str) -> bool {
        self.alarms.remove(id).is_some()
    }

    /// Re-arms scheduled alarms at most once per OS boot token, preventing Android double-boot.
    pub fn rearm_on_boot(&mut self, boot_id: &str, now_ms: u64) -> Vec<AlarmSpec> {
        if self.last_boot_id.as_deref() == Some(boot_id) {
            return Vec::new();
        }
        self.last_boot_id = Some(boot_id.into());
        self.alarms.retain(|_, a| a.fire_at_ms > now_ms);
        self.alarms.values().cloned().collect()
    }

    pub fn list(&self) -> Vec<AlarmSpec> {
        self.alarms.values().cloned().collect()
    }
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "Exact OS alarm scheduling without foreground-service crashes or double-boot re-arms."
            .into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![],
        enums: vec![],
        slices: vec![SliceDecl {
            name: "alarms".into(),
            link_unit: "exact_pkg_alarms_core".into(),
            shared_rust_core: Some("exact-pkg-alarms".into()),
            host_services: vec![],
            grants: vec![GrantSpec::Capability {
                name: "alarms.schedule".into(),
            }],
            contributions: vec![BundleContribution::AndroidPermission {
                name: "android.permission.SCHEDULE_EXACT_ALARM".into(),
            }],
            required_config_keys: vec![],
            doc: "Exact alarm scheduling and status queries.".into(),
        }],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: vec![Target::Ios, Target::Android],
            targets: vec![
                supported(Target::Ios, "AppleAlarmKitProvider"),
                supported(Target::Android, "AndroidExactAlarmProvider"),
                refused(
                    Target::Macos,
                    "macOS uses @exact/background or @exact/notifications.",
                ),
                refused(
                    Target::Tvos,
                    "tvOS does not support exact background alarms.",
                ),
                refused(
                    Target::Web,
                    "Web browsers do not provide exact wake alarms.",
                ),
                refused(
                    Target::Linux,
                    "Desktop Linux uses @exact/background schedules.",
                ),
                refused(
                    Target::Windows,
                    "Desktop Windows uses @exact/background schedules.",
                ),
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![
            op(
                "scheduleAlarm",
                ExecutionAffinity::Pool,
                TypeRef::Unit,
                "Schedule an exact alarm.",
            ),
            op(
                "cancelAlarm",
                ExecutionAffinity::Pool,
                TypeRef::Bool,
                "Cancel a scheduled alarm.",
            ),
            op(
                "alarmStatus",
                ExecutionAffinity::Pool,
                TypeRef::String {
                    max_bytes: Some(32),
                },
                "Query exact alarm permission status without mutating state.",
            ),
        ],
        published_values: vec![],
        streams: vec![],
        views: vec![],
        activation_roots: vec![ActivationRoot {
            id: "alarm-wake".into(),
            kind: ActivationKind::BackgroundWake,
            slice: "alarms".into(),
            prewarm_safe: false,
            delegate_hook: None,
        }],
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

fn op(name: &str, affinity: ExecutionAffinity, result: TypeRef, doc: &str) -> OperationDecl {
    OperationDecl {
        name: name.into(),
        slice: "alarms".into(),
        affinity,
        sync_from_owner: false,
        args: vec![],
        result,
        errors: vec!["InvalidFireTime".into(), "PermissionDenied".into()],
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
pub struct AlarmsReducer;

impl L1Reducer for AlarmsReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: json!({ "status": "granted" }),
            durable: json!({ "alarms": {} }),
        }
    }

    fn step(
        &self,
        state: &ReducerState,
        input: &ReducerInput,
        env: &StepEnv,
    ) -> (ReducerState, Vec<ReducerEffect>) {
        let mut next = state.clone();
        match input {
            ReducerInput::Call {
                request_id,
                operation,
                args,
            } => match operation.as_str() {
                "alarmStatus" => (
                    next,
                    vec![ReducerEffect::Reply {
                        request_id: *request_id,
                        result: Ok(state.session["status"].clone()),
                    }],
                ),
                "scheduleAlarm" => {
                    let id = args.get("id").and_then(Json::as_str).unwrap_or("");
                    let fire_at = args.get("fireAtMs").and_then(Json::as_u64).unwrap_or(0);
                    if id.trim().is_empty() || fire_at <= env.now_ms {
                        return (
                            next,
                            vec![ReducerEffect::Reply {
                                request_id: *request_id,
                                result: Err("InvalidFireTime".into()),
                            }],
                        );
                    }
                    if let Some(map) = next.durable["alarms"].as_object_mut() {
                        map.insert(id.into(), json!(fire_at));
                    }
                    (
                        next,
                        vec![
                            ReducerEffect::Wake {
                                wake_id: *request_id,
                                at_ms: fire_at,
                            },
                            ReducerEffect::Reply {
                                request_id: *request_id,
                                result: Ok(Json::Null),
                            },
                        ],
                    )
                }
                "cancelAlarm" => {
                    let id = args.get("id").and_then(Json::as_str).unwrap_or("");
                    let removed = next.durable["alarms"]
                        .as_object_mut()
                        .and_then(|m| m.remove(id))
                        .is_some();
                    (
                        next,
                        vec![ReducerEffect::Reply {
                            request_id: *request_id,
                            result: Ok(json!(removed)),
                        }],
                    )
                }
                _ => (
                    next,
                    vec![ReducerEffect::Reply {
                        request_id: *request_id,
                        result: Err(format!("unknown operation {operation}")),
                    }],
                ),
            },
            _ => (next, vec![]),
        }
    }
}
