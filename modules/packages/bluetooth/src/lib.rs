//! `@exact/bluetooth`: Cross-platform BLE GATT client with Web Bluetooth-compatible
//! naming, service/manufacturer scan filters, MTU negotiation, state restoration, and
//! `LosslessStream` characteristic notifications (LLP 1172.008.000 §3.6, LLP 1133.022).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_door::streams::LosslessStream;
use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

pub const PACKAGE_ID: &str = "@exact/bluetooth";
pub const MIN_ATT_MTU: u16 = 23;
pub const MAX_ATT_MTU: u16 = 517;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BluetoothError {
    Destroyed,
    InvalidUuid(String),
    InvalidMtu(u16),
    DeviceNotConnected(String),
    PayloadExceedsMtu { len: usize, max_value_len: usize },
}

/// Canonicalizes a 16-bit (`"180d"`), 32-bit, or 128-bit Bluetooth UUID into lowercase
/// canonical 128-bit UUID format per Bluetooth Core Spec Vol 3 Part B §2.5.1.
pub fn normalize_gatt_uuid(raw: &str) -> Result<String, BluetoothError> {
    let trimmed = raw.trim().trim_start_matches("0x").trim_start_matches("0X");
    if trimmed.len() == 4 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Ok(format!(
            "0000{}-0000-1000-8000-00805f9b34fb",
            trimmed.to_ascii_lowercase()
        ));
    }
    if trimmed.len() == 8 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Ok(format!(
            "{}-0000-1000-8000-00805f9b34fb",
            trimmed.to_ascii_lowercase()
        ));
    }
    let parts: Vec<&str> = raw.trim().split('-').collect();
    if parts.len() == 5
        && [8, 4, 4, 4, 12]
            .iter()
            .zip(&parts)
            .all(|(&len, p)| p.len() == len && p.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Ok(raw.trim().to_ascii_lowercase());
    }
    Err(BluetoothError::InvalidUuid(raw.into()))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScanFilter {
    pub service_uuids: Vec<String>,
    pub manufacturer_company_id: Option<u16>,
    pub name_prefix: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BleAdvertisement {
    pub device_id: String,
    pub name: Option<String>,
    pub service_uuids: Vec<String>,
    pub manufacturer_company_id: Option<u16>,
    pub rssi: i16,
}

impl ScanFilter {
    pub fn matches(&self, adv: &BleAdvertisement) -> Result<bool, BluetoothError> {
        if let Some(cid) = self.manufacturer_company_id {
            if adv.manufacturer_company_id != Some(cid) {
                return Ok(false);
            }
        }
        if let Some(prefix) = &self.name_prefix {
            if !adv
                .name
                .as_deref()
                .is_some_and(|n| n.starts_with(prefix.as_str()))
            {
                return Ok(false);
            }
        }
        if !self.service_uuids.is_empty() {
            let adv_norm: BTreeSet<String> = adv
                .service_uuids
                .iter()
                .filter_map(|u| normalize_gatt_uuid(u).ok())
                .collect();
            for req in &self.service_uuids {
                let norm = normalize_gatt_uuid(req)?;
                if !adv_norm.contains(&norm) {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GattNotification {
    pub device_id: String,
    pub characteristic_uuid: String,
    pub value: Vec<u8>,
}

/// Session-scoped BLE GATT manager with negotiated MTU bounds, lossless notifications,
/// restoration identifiers, and clean `destroy()` disconnecting peripherals.
pub struct BluetoothSession {
    destroyed: bool,
    connected: BTreeMap<String, u16>,
    notifications: LosslessStream<GattNotification>,
    restoration_id: Option<String>,
}

impl Default for BluetoothSession {
    fn default() -> Self {
        Self {
            destroyed: false,
            connected: BTreeMap::new(),
            notifications: LosslessStream::new(256),
            restoration_id: None,
        }
    }
}

impl BluetoothSession {
    pub fn set_restoration_id(&mut self, id: impl Into<String>) {
        self.restoration_id = Some(id.into());
    }

    pub fn connect(&mut self, device_id: &str) -> Result<(), BluetoothError> {
        if self.destroyed {
            return Err(BluetoothError::Destroyed);
        }
        self.connected.insert(device_id.into(), MIN_ATT_MTU);
        Ok(())
    }

    pub fn negotiate_mtu(
        &mut self,
        device_id: &str,
        requested: u16,
    ) -> Result<u16, BluetoothError> {
        if self.destroyed {
            return Err(BluetoothError::Destroyed);
        }
        if !(MIN_ATT_MTU..=MAX_ATT_MTU).contains(&requested) {
            return Err(BluetoothError::InvalidMtu(requested));
        }
        let mtu = self
            .connected
            .get_mut(device_id)
            .ok_or_else(|| BluetoothError::DeviceNotConnected(device_id.into()))?;
        *mtu = requested;
        Ok(*mtu)
    }

    /// Validates GATT write payload fits within ATT payload limit (`mtu - 3`).
    pub fn validate_write(
        &self,
        device_id: &str,
        characteristic_uuid: &str,
        payload: &[u8],
    ) -> Result<String, BluetoothError> {
        if self.destroyed {
            return Err(BluetoothError::Destroyed);
        }
        let norm = normalize_gatt_uuid(characteristic_uuid)?;
        let mtu = *self
            .connected
            .get(device_id)
            .ok_or_else(|| BluetoothError::DeviceNotConnected(device_id.into()))?;
        let max_value_len = (mtu as usize).saturating_sub(3);
        if payload.len() > max_value_len {
            return Err(BluetoothError::PayloadExceedsMtu {
                len: payload.len(),
                max_value_len,
            });
        }
        Ok(norm)
    }

    pub fn push_notification(&mut self, notif: GattNotification) -> Result<(), BluetoothError> {
        if self.destroyed {
            return Err(BluetoothError::Destroyed);
        }
        let _ = self.notifications.push(notif);
        Ok(())
    }

    pub fn drain_notifications(&mut self) -> Vec<GattNotification> {
        let mut out = Vec::new();
        let _ = self.notifications.drain_batch(256, |b| {
            out.extend_from_slice(b);
            Ok(())
        });
        out
    }

    pub fn connected_count(&self) -> usize {
        self.connected.len()
    }

    pub fn destroy(&mut self) {
        self.destroyed = true;
        self.connected.clear();
        self.notifications.end_clean();
    }
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "BLE GATT discovery, read/write, MTU negotiation, state restoration, and lossless notify streams."
            .into(),
        allowed_profiles: vec![],
        coordinators: vec![CoordinatorDecl {
            name: "ble-central-manager".into(),
            policy: CoordinatorPolicy::Share,
        }],
        shapes: vec![ShapeDecl {
            name: "BleDevice".into(),
            fields: vec![
                FieldDecl {
                    name: "id".into(),
                    ty: TypeRef::String {
                        max_bytes: Some(128),
                    },
                    optional: false,
                    doc: "Peripheral identifier.".into(),
                },
                FieldDecl {
                    name: "mtu".into(),
                    ty: TypeRef::Int {
                        min: Some(23),
                        max: Some(517),
                    },
                    optional: false,
                    doc: "Negotiated ATT MTU.".into(),
                },
            ],
            doc: "Connected BLE GATT peripheral.".into(),
        }],
        enums: vec![],
        slices: vec![SliceDecl {
            name: "gatt".into(),
            link_unit: "exact_pkg_bluetooth_gatt".into(),
            shared_rust_core: Some("exact-pkg-bluetooth".into()),
            host_services: vec![],
            grants: vec![GrantSpec::Capability {
                name: "bluetooth.gatt".into(),
            }],
            contributions: vec![
                BundleContribution::InfoPlist {
                    key: "NSBluetoothAlwaysUsageDescription".into(),
                    value: "Connect to Bluetooth Low Energy devices.".into(),
                },
                BundleContribution::AndroidPermission {
                    name: "android.permission.BLUETOOTH_SCAN".into(),
                },
                BundleContribution::AndroidPermission {
                    name: "android.permission.BLUETOOTH_CONNECT".into(),
                },
            ],
            required_config_keys: vec![],
            doc: "BLE GATT central scanning, connections, characteristics, and notifications."
                .into(),
        }],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: vec![
                Target::Ios,
                Target::Macos,
                Target::Android,
                Target::Linux,
                Target::Windows,
                Target::Web,
            ],
            targets: vec![
                TargetSupport {
                    target: Target::Ios,
                    supported: true,
                    min_os: None,
                    refusal_reason: None,
                    binding: Some("CoreBluetooth".into()),
                    predicates: vec![],
                    receipt_class: ReceiptClass::PeripheralRig,
                },
                TargetSupport {
                    target: Target::Macos,
                    supported: true,
                    min_os: None,
                    refusal_reason: None,
                    binding: Some("CoreBluetooth".into()),
                    predicates: vec![],
                    receipt_class: ReceiptClass::PeripheralRig,
                },
                TargetSupport {
                    target: Target::Android,
                    supported: true,
                    min_os: None,
                    refusal_reason: None,
                    binding: Some("AndroidBluetoothGatt".into()),
                    predicates: vec![],
                    receipt_class: ReceiptClass::PeripheralRig,
                },
                TargetSupport {
                    target: Target::Linux,
                    supported: true,
                    min_os: None,
                    refusal_reason: None,
                    binding: Some("BlueZDBus".into()),
                    predicates: vec![],
                    receipt_class: ReceiptClass::PeripheralRig,
                },
                TargetSupport {
                    target: Target::Windows,
                    supported: true,
                    min_os: None,
                    refusal_reason: None,
                    binding: Some("WinRtBluetoothLE".into()),
                    predicates: vec![],
                    receipt_class: ReceiptClass::PeripheralRig,
                },
                TargetSupport {
                    target: Target::Web,
                    supported: true,
                    min_os: None,
                    refusal_reason: None,
                    binding: Some("WebBluetooth".into()),
                    predicates: vec![],
                    receipt_class: ReceiptClass::PeripheralRig,
                },
                TargetSupport {
                    target: Target::Tvos,
                    supported: false,
                    min_os: None,
                    refusal_reason: Some("Peripheral GATT scanning is limited on tvOS.".into()),
                    binding: None,
                    predicates: vec![],
                    receipt_class: ReceiptClass::PeripheralRig,
                },
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![OperationDecl {
            name: "connect".into(),
            slice: "gatt".into(),
            affinity: ExecutionAffinity::Pool,
            sync_from_owner: false,
            args: vec![FieldDecl {
                name: "deviceId".into(),
                ty: TypeRef::String {
                    max_bytes: Some(128),
                },
                optional: false,
                doc: "Target peripheral ID.".into(),
            }],
            result: TypeRef::Named {
                name: "BleDevice".into(),
            },
            errors: vec!["DeviceNotFound".into(), "InvalidMtu".into()],
            resources: vec![ResourceKey::new(PACKAGE_ID, "gatt-link")],
            coordinators: vec!["ble-central-manager".into()],
            contention: ContentionPolicy::Queue,
            retain_lease_across_callbacks: false,
            callbacks: vec![],
            durable: None,
            grants: vec![GrantSpec::Capability {
                name: "bluetooth.gatt".into(),
            }],
            requires_user_activation: false,
            requires_foreground: false,
            doc: "Connect to a BLE GATT peripheral.".into(),
        }],
        published_values: vec![],
        streams: vec![StreamDecl {
            name: "gattNotifications".into(),
            slice: "gatt".into(),
            item: TypeRef::Bytes {
                max_bytes: Some(517),
            },
            contract: StreamContract::Lossless { capacity: 256 },
            grants: vec![GrantSpec::Capability {
                name: "bluetooth.gatt".into(),
            }],
            doc: "Ordered lossless GATT characteristic notification stream.".into(),
        }],
        views: vec![],
        activation_roots: vec![],
    }
}

#[derive(Clone, Default)]
pub struct BluetoothReducer;

impl L1Reducer for BluetoothReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: json!({ "connected": [] }),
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
            if operation == "connect" {
                let id = args
                    .get("deviceId")
                    .and_then(|v| v.as_str())
                    .unwrap_or("dev-1");
                if let Some(arr) = next.session["connected"].as_array_mut() {
                    arr.push(json!(id));
                }
                return (
                    next,
                    vec![ReducerEffect::Reply {
                        request_id: *request_id,
                        result: Ok(json!({ "id": id, "mtu": 247 })),
                    }],
                );
            }
        }
        (next, vec![])
    }
}
