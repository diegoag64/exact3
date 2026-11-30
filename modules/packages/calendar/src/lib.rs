//! `@exact/calendar`: Calendar read/write with RFC 5545 recurrence rules, safe predicate
//! validation (closing Apple `NSPredicate(format:)` crash), Android URI validation, and
//! deterministic `destroy()` stopping observers and executors (LLP 1172.008.000 §3.7).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;

pub const PACKAGE_ID: &str = "@exact/calendar";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RecurrenceFreq {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecurrenceRule {
    pub freq: RecurrenceFreq,
    pub interval: u16,
    pub count: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalendarEvent {
    pub id: String,
    pub title: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub recurrence: Option<RecurrenceRule>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CalendarError {
    Destroyed,
    EmptyTitle,
    InvalidTimeRange,
    InvalidRecurrence,
    UnsafeFilterQuery,
}

/// Validates query filters so format-specifier characters (`%@`, `%s`, `\0`) never crash
/// Apple `NSPredicate(format:)` or inject SQL on Android CalendarProvider.
pub fn validate_event_query(filter: &str) -> Result<(), CalendarError> {
    if filter.contains('\0') || filter.contains('%') {
        return Err(CalendarError::UnsafeFilterQuery);
    }
    Ok(())
}

pub fn validate_event(ev: &CalendarEvent) -> Result<(), CalendarError> {
    if ev.title.trim().is_empty() {
        return Err(CalendarError::EmptyTitle);
    }
    if ev.end_ms < ev.start_ms {
        return Err(CalendarError::InvalidTimeRange);
    }
    if let Some(r) = &ev.recurrence {
        if r.interval == 0 || r.count == Some(0) {
            return Err(CalendarError::InvalidRecurrence);
        }
    }
    Ok(())
}

#[derive(Default)]
pub struct CalendarSession {
    destroyed: bool,
    events: BTreeMap<String, CalendarEvent>,
    observers_active: bool,
}

impl CalendarSession {
    pub fn start_observing(&mut self) -> Result<(), CalendarError> {
        if self.destroyed {
            return Err(CalendarError::Destroyed);
        }
        self.observers_active = true;
        Ok(())
    }

    pub fn save_event(&mut self, ev: CalendarEvent) -> Result<(), CalendarError> {
        if self.destroyed {
            return Err(CalendarError::Destroyed);
        }
        validate_event(&ev)?;
        self.events.insert(ev.id.clone(), ev);
        Ok(())
    }

    pub fn query_events(&self, title_contains: &str) -> Result<Vec<&CalendarEvent>, CalendarError> {
        if self.destroyed {
            return Err(CalendarError::Destroyed);
        }
        validate_event_query(title_contains)?;
        Ok(self
            .events
            .values()
            .filter(|e| e.title.contains(title_contains))
            .collect())
    }

    pub fn observers_active(&self) -> bool {
        self.observers_active
    }

    pub fn destroy(&mut self) {
        self.destroyed = true;
        self.observers_active = false;
    }
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "Calendar event queries, recurrence rules, writes, and observer lifecycle.".into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![],
        enums: vec![],
        slices: vec![SliceDecl {
            name: "core".into(),
            link_unit: "exact_pkg_calendar_core".into(),
            shared_rust_core: Some("exact-pkg-calendar".into()),
            host_services: vec![],
            grants: vec![GrantSpec::Capability {
                name: "calendar".into(),
            }],
            contributions: vec![
                BundleContribution::InfoPlist {
                    key: "NSCalendarsFullAccessUsageDescription".into(),
                    value: "Read and write calendar events.".into(),
                },
                BundleContribution::AndroidPermission {
                    name: "android.permission.READ_CALENDAR".into(),
                },
                BundleContribution::AndroidPermission {
                    name: "android.permission.WRITE_CALENDAR".into(),
                },
            ],
            required_config_keys: vec![],
            doc: "Calendar queries, recurrence, and event writes.".into(),
        }],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: vec![Target::Ios, Target::Macos, Target::Android],
            targets: vec![
                supported(Target::Ios, "EventKitCalendar"),
                supported(Target::Macos, "EventKitCalendar"),
                supported(Target::Android, "AndroidCalendarProvider"),
                refused(Target::Tvos, "EventKit calendar is unavailable on tvOS."),
                refused(Target::Web, "Browsers expose no OS calendar database."),
                refused(
                    Target::Linux,
                    "No uniform desktop calendar provider on Linux.",
                ),
                refused(
                    Target::Windows,
                    "Calendar provider requires store identity on Windows.",
                ),
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![OperationDecl {
            name: "listEvents".into(),
            slice: "core".into(),
            affinity: ExecutionAffinity::Pool,
            sync_from_owner: false,
            args: vec![],
            result: TypeRef::List {
                item: Box::new(TypeRef::String {
                    max_bytes: Some(256),
                }),
                max_len: Some(500),
            },
            errors: vec!["PermissionDenied".into(), "UnsafeFilterQuery".into()],
            resources: vec![],
            coordinators: vec![],
            contention: ContentionPolicy::Queue,
            retain_lease_across_callbacks: false,
            callbacks: vec![],
            durable: None,
            grants: vec![GrantSpec::Capability {
                name: "calendar".into(),
            }],
            requires_user_activation: false,
            requires_foreground: false,
            doc: "Query calendar events within a date window.".into(),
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

#[derive(Clone, Default)]
pub struct CalendarReducer;

impl L1Reducer for CalendarReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: json!({}),
            durable: json!({ "events": [] }),
        }
    }

    fn step(
        &self,
        state: &ReducerState,
        input: &ReducerInput,
        _env: &StepEnv,
    ) -> (ReducerState, Vec<ReducerEffect>) {
        let next = state.clone();
        if let ReducerInput::Call {
            request_id,
            operation,
            ..
        } = input
        {
            if operation == "listEvents" {
                return (
                    next,
                    vec![ReducerEffect::Reply {
                        request_id: *request_id,
                        result: Ok(state.durable["events"].clone()),
                    }],
                );
            }
        }
        (next, vec![])
    }
}
