//! `@exact/process`: Desktop child processes and interactive PTYs decoupled from the core
//! runner (no `include_str!`, no base64-over-pseudo-HTTP), with minimal safe default `env`
//! (never leaking full host `env` past `env.read` grants), PTY `resize(cols, rows)`,
//! Windows Job Object + ConPTY support, and optional OS sandboxing profiles
//! (Seatbelt / Landlock / AppContainer; LLP 1172.008.000 §3.4).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

pub const PACKAGE_ID: &str = "@exact/process";

/// Minimal safe environment allowlist forwarded when no explicit `env.read` grants exist.
pub const SAFE_DEFAULT_ENV_KEYS: &[&str] =
    &["PATH", "LANG", "LC_ALL", "TERM", "TMPDIR", "SystemRoot"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SandboxProfile {
    None,
    SeatbeltReadOnly,
    LandlockWorkspace,
    WindowsAppContainer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PtySize {
    pub cols: u16,
    pub rows: u16,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpawnSpec {
    pub program: String,
    pub args: Vec<String>,
    pub pty: Option<PtySize>,
    pub sandbox: SandboxProfile,
    pub requested_host_env: Vec<String>,
    pub explicit_env: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProcessError {
    Destroyed,
    EmptyProgram,
    EnvReadGrantDenied(String),
    InvalidPtySize(PtySize),
    UnknownChild(u64),
}

/// Builds a child process's environment strictly from `SAFE_DEFAULT_ENV_KEYS`, explicitly
/// granted `env.read` host keys, and caller-supplied overrides — never leaking host secrets.
pub fn build_child_env(
    host_env: &BTreeMap<String, String>,
    granted_env_keys: &BTreeSet<String>,
    requested_host_env: &[String],
    explicit_env: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, ProcessError> {
    let mut out = BTreeMap::new();
    for key in SAFE_DEFAULT_ENV_KEYS {
        if let Some(val) = host_env.get(*key) {
            out.insert((*key).to_string(), val.clone());
        }
    }
    for req in requested_host_env {
        if !SAFE_DEFAULT_ENV_KEYS.contains(&req.as_str()) && !granted_env_keys.contains(req) {
            return Err(ProcessError::EnvReadGrantDenied(req.clone()));
        }
        if let Some(val) = host_env.get(req) {
            out.insert(req.clone(), val.clone());
        }
    }
    for (k, v) in explicit_env {
        out.insert(k.clone(), v.clone());
    }
    Ok(out)
}

pub fn validate_pty_size(size: PtySize) -> Result<(), ProcessError> {
    if size.cols == 0 || size.rows == 0 || size.cols > 1000 || size.rows > 500 {
        return Err(ProcessError::InvalidPtySize(size));
    }
    Ok(())
}

/// Session-scoped child process & PTY table guaranteeing deterministic reaping on `destroy()`.
#[derive(Default)]
pub struct ProcessSession {
    destroyed: bool,
    next_id: u64,
    children: BTreeMap<u64, (SpawnSpec, BTreeMap<String, String>)>,
    reaped_on_destroy: Vec<u64>,
}

impl ProcessSession {
    pub fn spawn(
        &mut self,
        spec: SpawnSpec,
        host_env: &BTreeMap<String, String>,
        granted_env_keys: &BTreeSet<String>,
    ) -> Result<u64, ProcessError> {
        if self.destroyed {
            return Err(ProcessError::Destroyed);
        }
        if spec.program.trim().is_empty() {
            return Err(ProcessError::EmptyProgram);
        }
        if let Some(sz) = spec.pty {
            validate_pty_size(sz)?;
        }
        let env = build_child_env(
            host_env,
            granted_env_keys,
            &spec.requested_host_env,
            &spec.explicit_env,
        )?;
        self.next_id += 1;
        let id = self.next_id;
        self.children.insert(id, (spec, env));
        Ok(id)
    }

    pub fn resize_pty(&mut self, child_id: u64, size: PtySize) -> Result<(), ProcessError> {
        validate_pty_size(size)?;
        let (spec, _) = self
            .children
            .get_mut(&child_id)
            .ok_or(ProcessError::UnknownChild(child_id))?;
        spec.pty = Some(size);
        Ok(())
    }

    pub fn child_env(&self, child_id: u64) -> Option<&BTreeMap<String, String>> {
        self.children.get(&child_id).map(|(_, e)| e)
    }

    pub fn reaped_on_destroy(&self) -> &[u64] {
        &self.reaped_on_destroy
    }

    pub fn destroy(&mut self) {
        self.destroyed = true;
        self.reaped_on_destroy.extend(self.children.keys().copied());
        self.children.clear();
    }
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "Desktop child processes and interactive PTYs with safe minimal env and sandboxing."
            .into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![],
        enums: vec![],
        slices: vec![SliceDecl {
            name: "spawn".into(),
            link_unit: "exact_pkg_process_spawn".into(),
            shared_rust_core: Some("exact-pkg-process".into()),
            host_services: vec![],
            grants: vec![GrantSpec::Capability {
                name: "process.spawn".into(),
            }],
            contributions: vec![],
            required_config_keys: vec![],
            doc: "Async child process and interactive PTY management.".into(),
        }],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: vec![Target::Macos, Target::Linux, Target::Windows],
            targets: vec![
                supported(Target::Macos, "KqueuePosixPty"),
                supported(Target::Linux, "EpollPosixPty"),
                supported(Target::Windows, "Win32JobObjectConPty"),
                refused(
                    Target::Ios,
                    "Spawning arbitrary subprocesses is prohibited on iOS.",
                ),
                refused(
                    Target::Tvos,
                    "Spawning arbitrary subprocesses is prohibited on tvOS.",
                ),
                refused(
                    Target::Android,
                    "General desktop subprocess execution is unsupported on Android.",
                ),
                refused(Target::Web, "Subprocesses are unavailable inside browsers."),
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![OperationDecl {
            name: "spawn".into(),
            slice: "spawn".into(),
            affinity: ExecutionAffinity::Pool,
            sync_from_owner: false,
            args: vec![FieldDecl {
                name: "program".into(),
                ty: TypeRef::String {
                    max_bytes: Some(1024),
                },
                optional: false,
                doc: "Executable name or path.".into(),
            }],
            result: TypeRef::Int {
                min: Some(1),
                max: None,
            },
            errors: vec!["EmptyProgram".into(), "EnvReadGrantDenied".into()],
            resources: vec![],
            coordinators: vec![],
            contention: ContentionPolicy::Queue,
            retain_lease_across_callbacks: false,
            callbacks: vec![],
            durable: None,
            grants: vec![GrantSpec::Capability {
                name: "process.spawn".into(),
            }],
            requires_user_activation: false,
            requires_foreground: false,
            doc: "Spawn a child process or interactive PTY.".into(),
        }],
        published_values: vec![],
        streams: vec![StreamDecl {
            name: "stdout".into(),
            slice: "spawn".into(),
            item: TypeRef::Bytes {
                max_bytes: Some(65536),
            },
            contract: StreamContract::Lossless { capacity: 256 },
            grants: vec![GrantSpec::Capability {
                name: "process.spawn".into(),
            }],
            doc: "Async event-driven child stdout stream.".into(),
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
pub struct ProcessReducer;

impl L1Reducer for ProcessReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: json!({ "nextPid": 1 }),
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
            if operation == "spawn" {
                let pid = next.session["nextPid"].as_u64().unwrap_or(1);
                next.session["nextPid"] = json!(pid + 1);
                return (
                    next,
                    vec![ReducerEffect::Reply {
                        request_id: *request_id,
                        result: Ok(json!(pid)),
                    }],
                );
            }
        }
        (next, vec![])
    }
}
