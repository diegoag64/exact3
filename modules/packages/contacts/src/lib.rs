//! `@exact/contacts`: Contact reads, writes, strict Android `ContactsContract` URI
//! validation, null-field guards, and deterministic `destroy()` stopping observers and
//! executors (LLP 1172.008.000 §3.7).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;

pub const PACKAGE_ID: &str = "@exact/contacts";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContactRecord {
    pub id: String,
    pub display_name: String,
    pub phones: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContactsError {
    Destroyed,
    EmptyDisplayName,
    UnsafeContactUri(String),
}

/// Strictly validates Android `ContactsContract` URIs before `Uri.parse` / `ContentResolver`
/// queries (LLP 1172.008.000 §3.7).
pub fn validate_android_contact_uri(uri: &str) -> Result<(), ContactsError> {
    if uri.contains("..") || uri.contains('?') || uri.contains('#') {
        return Err(ContactsError::UnsafeContactUri(uri.into()));
    }
    if let Some(id) = uri.strip_prefix("content://com.android.contacts/contacts/") {
        if !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) {
            return Ok(());
        }
    }
    Err(ContactsError::UnsafeContactUri(uri.into()))
}

#[derive(Default)]
pub struct ContactsSession {
    destroyed: bool,
    contacts: BTreeMap<String, ContactRecord>,
    observers_active: bool,
}

impl ContactsSession {
    pub fn start_observing(&mut self) -> Result<(), ContactsError> {
        if self.destroyed {
            return Err(ContactsError::Destroyed);
        }
        self.observers_active = true;
        Ok(())
    }

    pub fn upsert_contact(&mut self, record: ContactRecord) -> Result<(), ContactsError> {
        if self.destroyed {
            return Err(ContactsError::Destroyed);
        }
        if record.display_name.trim().is_empty() {
            return Err(ContactsError::EmptyDisplayName);
        }
        self.contacts.insert(record.id.clone(), record);
        Ok(())
    }

    pub fn count(&self) -> usize {
        self.contacts.len()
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
        doc: "Contacts address book reads, writes, strict URI validation, and observer teardown."
            .into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![],
        enums: vec![],
        slices: vec![SliceDecl {
            name: "core".into(),
            link_unit: "exact_pkg_contacts_core".into(),
            shared_rust_core: Some("exact-pkg-contacts".into()),
            host_services: vec![],
            grants: vec![GrantSpec::Capability {
                name: "contacts".into(),
            }],
            contributions: vec![
                BundleContribution::InfoPlist {
                    key: "NSContactsUsageDescription".into(),
                    value: "Read and save contacts.".into(),
                },
                BundleContribution::AndroidPermission {
                    name: "android.permission.READ_CONTACTS".into(),
                },
                BundleContribution::AndroidPermission {
                    name: "android.permission.WRITE_CONTACTS".into(),
                },
            ],
            required_config_keys: vec![],
            doc: "Contacts read/write slice.".into(),
        }],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: vec![Target::Ios, Target::Macos, Target::Android],
            targets: vec![
                supported(Target::Ios, "AppleContactsFramework"),
                supported(Target::Macos, "AppleContactsFramework"),
                supported(Target::Android, "AndroidContactsContract"),
                refused(Target::Tvos, "Contacts framework is unavailable on tvOS."),
                refused(
                    Target::Web,
                    "Web Contact Picker lacks full address-book parity.",
                ),
                refused(Target::Linux, "No uniform desktop contacts store on Linux."),
                refused(
                    Target::Windows,
                    "Contacts store requires store identity on Windows.",
                ),
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![OperationDecl {
            name: "listContacts".into(),
            slice: "core".into(),
            affinity: ExecutionAffinity::Pool,
            sync_from_owner: false,
            args: vec![],
            result: TypeRef::List {
                item: Box::new(TypeRef::String {
                    max_bytes: Some(256),
                }),
                max_len: Some(1000),
            },
            errors: vec!["PermissionDenied".into()],
            resources: vec![],
            coordinators: vec![],
            contention: ContentionPolicy::Queue,
            retain_lease_across_callbacks: false,
            callbacks: vec![],
            durable: None,
            grants: vec![GrantSpec::Capability {
                name: "contacts".into(),
            }],
            requires_user_activation: false,
            requires_foreground: false,
            doc: "List authorized address-book contacts.".into(),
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
pub struct ContactsReducer;

impl L1Reducer for ContactsReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: json!({}),
            durable: json!({ "contacts": [] }),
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
            if operation == "listContacts" {
                return (
                    next,
                    vec![ReducerEffect::Reply {
                        request_id: *request_id,
                        result: Ok(state.durable["contacts"].clone()),
                    }],
                );
            }
        }
        (next, vec![])
    }
}
