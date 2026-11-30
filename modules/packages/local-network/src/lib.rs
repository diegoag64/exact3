//! `@exact/local-network`: DNS-SD / mDNS service discovery and advertising across
//! Bonjour, Android NSD, Linux Avahi, and Windows `DnsServiceBrowse`
//! (LLP 1172.008.000 §2, §3.7).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_door::streams::LosslessStream;
use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};

pub const PACKAGE_ID: &str = "@exact/local-network";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveredService {
    pub instance_name: String,
    pub service_type: String,
    pub port: u16,
    pub txt: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DnsSdError {
    InvalidServiceType(String),
    InvalidPort,
    GrantScopeMismatch { requested: String, granted: String },
}

/// Validates RFC 6763 DNS-SD service type (`_<1..15 label>._tcp` or `._udp`).
pub fn validate_service_type(service_type: &str) -> Result<String, DnsSdError> {
    let trimmed = service_type.trim().trim_end_matches('.');
    let Some((svc, proto)) = trimmed.split_once('.') else {
        return Err(DnsSdError::InvalidServiceType(service_type.into()));
    };
    if proto != "_tcp" && proto != "_udp" {
        return Err(DnsSdError::InvalidServiceType(service_type.into()));
    }
    let Some(label) = svc.strip_prefix('_') else {
        return Err(DnsSdError::InvalidServiceType(service_type.into()));
    };
    if label.is_empty()
        || label.len() > 15
        || label.starts_with('-')
        || label.ends_with('-')
        || !label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        return Err(DnsSdError::InvalidServiceType(service_type.into()));
    }
    Ok(format!("_{}.{}", label.to_ascii_lowercase(), proto))
}

/// Checks that a requested DNS-SD browse/publish type matches an explicit `net.dns-sd` grant.
pub fn enforce_dns_sd_grant(service_type: &str, granted_type: &str) -> Result<String, DnsSdError> {
    let req = validate_service_type(service_type)?;
    let grant = validate_service_type(granted_type)?;
    if req != grant {
        return Err(DnsSdError::GrantScopeMismatch {
            requested: req,
            granted: grant,
        });
    }
    Ok(req)
}

pub struct DiscoverySession {
    stream: LosslessStream<DiscoveredService>,
}

impl DiscoverySession {
    pub fn new(capacity: u32) -> Self {
        Self {
            stream: LosslessStream::new(capacity),
        }
    }

    pub fn record(&mut self, svc: DiscoveredService) -> Result<(), String> {
        validate_service_type(&svc.service_type).map_err(|e| format!("{e:?}"))?;
        if svc.port == 0 {
            return Err("InvalidPort".into());
        }
        self.stream.push(svc).map_err(|e| format!("{e:?}"))
    }

    pub fn drain(&mut self, max_items: usize) -> Vec<DiscoveredService> {
        let mut out = Vec::new();
        let _ = self.stream.drain_batch(max_items, |batch| {
            out.extend_from_slice(batch);
            Ok(())
        });
        out
    }

    pub fn destroy(&mut self) {
        self.stream.end_clean();
    }
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "DNS-SD / mDNS peer service discovery across Bonjour, NSD, Avahi, and Win32.".into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![],
        enums: vec![],
        slices: vec![SliceDecl {
            name: "dns-sd".into(),
            link_unit: "exact_pkg_local_network_dnssd".into(),
            shared_rust_core: Some("exact-pkg-local-network".into()),
            host_services: vec![],
            grants: vec![GrantSpec::Capability {
                name: "net.dns-sd".into(),
            }],
            contributions: vec![BundleContribution::InfoPlist {
                key: "NSLocalNetworkUsageDescription".into(),
                value: "Discover companion services on the same network.".into(),
            }],
            required_config_keys: vec![],
            doc: "Scoped DNS-SD browsing and service advertising.".into(),
        }],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: vec![
                Target::Ios,
                Target::Macos,
                Target::Tvos,
                Target::Android,
                Target::Linux,
                Target::Windows,
            ],
            targets: vec![
                supported(Target::Ios, "BonjourNetworkBrowser"),
                supported(Target::Macos, "BonjourNetworkBrowser"),
                supported(Target::Tvos, "BonjourNetworkBrowser"),
                supported(Target::Android, "AndroidNsdManagerBrowser"),
                refused(
                    Target::Web,
                    "Web browsers cannot browse raw mDNS/DNS-SD services.",
                ),
                supported(Target::Linux, "AvahiDnsSdBrowser"),
                supported(Target::Windows, "Win32DnsServiceBrowse"),
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![
            op(
                "startBrowse",
                "Browse for DNS-SD services of one granted service type.",
            ),
            op(
                "advertise",
                "Advertise a service instance on the link-level network.",
            ),
        ],
        published_values: vec![],
        streams: vec![StreamDecl {
            name: "services".into(),
            slice: "dns-sd".into(),
            item: TypeRef::String {
                max_bytes: Some(512),
            },
            contract: StreamContract::Lossless { capacity: 128 },
            grants: vec![],
            doc: "Lossless stream of discovered and departed DNS-SD services.".into(),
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
        receipt_class: ReceiptClass::PeripheralRig,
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
        receipt_class: ReceiptClass::PeripheralRig,
    }
}

fn op(name: &str, doc: &str) -> OperationDecl {
    OperationDecl {
        name: name.into(),
        slice: "dns-sd".into(),
        affinity: ExecutionAffinity::Pool,
        sync_from_owner: false,
        args: vec![FieldDecl {
            name: "serviceType".into(),
            ty: TypeRef::String {
                max_bytes: Some(32),
            },
            optional: false,
            doc: "RFC 6763 DNS-SD service type such as _http._tcp.".into(),
        }],
        result: TypeRef::Unit,
        errors: vec!["InvalidServiceType".into(), "GrantScopeMismatch".into()],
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
pub struct LocalNetworkReducer;

impl L1Reducer for LocalNetworkReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: json!({ "browsing": [] }),
            durable: Json::Null,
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
            if operation == "startBrowse" {
                let svc = args.get("serviceType").and_then(Json::as_str).unwrap_or("");
                match validate_service_type(svc) {
                    Ok(canon) => {
                        if let Some(arr) = next.session["browsing"].as_array_mut() {
                            arr.push(json!(canon));
                        }
                        return (
                            next,
                            vec![ReducerEffect::Reply {
                                request_id: *request_id,
                                result: Ok(Json::Null),
                            }],
                        );
                    }
                    Err(_) => {
                        return (
                            next,
                            vec![ReducerEffect::Reply {
                                request_id: *request_id,
                                result: Err("InvalidServiceType".into()),
                            }],
                        );
                    }
                }
            }
        }
        (next, vec![])
    }
}
