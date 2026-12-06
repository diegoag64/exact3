//! Session-scoped progressive-discovery stdio MCP (`2025-03-26`) bridge over Exact 3
//! [`AgentManifest`](contract::agent_manifest::AgentManifest) and closed
//! [`exact_operation`] rules (LLP 1213.002).
//!
//! Zero process-wide mutable state (`P12`); zero shipping app binaries link this crate (`P9`).

#![forbid(unsafe_code)]

mod tools;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;
use std::io::{self, BufRead, Read, Write};

use contract::agent_manifest::{mcp_progressive_tools, AgentManifest};
use exact_operation::form::Checked;
use exact_operation::{CommitReceipt, DelegationPolicy, EffectCeiling, Reads};
use serde::Serialize;
use serde_json::{json, Value};

/// Maximum incoming JSON-RPC frame size in bytes (LLP 1213.002 D1).
pub const MAX_FRAME_BYTES: usize = 65_536;
/// Maximum retained host-only delegation audit entries per session (LLP 1213.002 D3).
pub const AUDIT_CAP: usize = 128;
/// Maximum consumed receipts tracked for A-B-A replay protection per session.
pub const CONSUMED_RECEIPT_CAP: usize = 128;
/// Maximum candidates accepted per `probe` call.
pub const MAX_PROBE_CANDIDATES: usize = 32;
/// MCP protocol version advertised by `initialize`.
pub const MCP_PROTOCOL_VERSION: &str = "2025-03-26";

/// Owned, session-scoped delegation policy (zero globals, `P12`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnedDelegationPolicy {
    pub ceiling: EffectCeiling,
    pub allowed_collections: Option<Vec<u16>>,
    pub max_changed_rows: usize,
    pub max_changed_fields: usize,
}

impl OwnedDelegationPolicy {
    pub fn as_policy(&self) -> DelegationPolicy<'_> {
        DelegationPolicy {
            ceiling: self.ceiling,
            allowed_collections: self.allowed_collections.as_deref(),
            max_changed_rows: self.max_changed_rows,
            max_changed_fields: self.max_changed_fields,
        }
    }
}

/// Request handed to [`OperationHost::approve`] before committing a mutating operation.
#[derive(Clone, Copy, Debug)]
pub struct ApprovalRequest<'a> {
    pub delegate_id: &'a str,
    pub operation: &'a str,
    pub receipt: CommitReceipt,
    pub changed_rows: usize,
    pub changed_fields: usize,
}

/// Owned scalar value used in committed operation change batches.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub enum OwnedValue {
    Text(String),
    Int(i64),
    Bool(bool),
}

/// Owned net row change passed to [`OperationHost::commit`] after policy and receipt verification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommittedChange {
    pub collection: u16,
    pub key: Vec<OwnedValue>,
    pub fields: Vec<(u32, OwnedValue)>,
}

/// Host storage and optional confirmation hook backing an [`McpSession`] (LLP 1213.002 D1).
pub trait OperationHost {
    type Row: Copy;
    type ReadError: fmt::Display;
    type Snapshot<'a>: Reads<'a, Row = Self::Row, Error = Self::ReadError>
    where
        Self: 'a;

    fn snapshot(&self) -> Self::Snapshot<'_>;

    /// Out-of-band human confirmation hook invoked before committing a mutating write (no default
    /// body, `P13`).
    fn approve(&self, request: &ApprovalRequest<'_>) -> Result<(), String>;

    /// Atomically apply the verified net changes produced by `operation`.
    fn commit(&mut self, operation: &str, changes: &[CommittedChange]) -> Result<(), String>;
}

/// One registered closed operation exposed through `describe`, `probe`, `dry_run`, and `invoke`.
#[derive(Debug)]
pub struct RegisteredOperation {
    pub name: String,
    pub description: String,
    pub form: Checked,
    pub param_names: Vec<String>,
    pub refusal_codes: Vec<String>,
    pub handoff_route: Option<String>,
}

/// Refusal returned when registering an invalid [`RegisteredOperation`] (`P13`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegisterError {
    EmptyName,
    DuplicateName(String),
    ParamCountMismatch { expected: usize, found: usize },
    InvalidParamName(String),
    DuplicateParamName(String),
    InvalidHandoffRoute(String),
}

impl fmt::Display for RegisterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyName => write!(f, "operation name must not be empty"),
            Self::DuplicateName(n) => write!(f, "duplicate operation `{n}`"),
            Self::ParamCountMismatch { expected, found } => {
                write!(f, "expected {expected} parameter names, found {found}")
            }
            Self::InvalidParamName(p) => write!(f, "invalid parameter name `{p}`"),
            Self::DuplicateParamName(p) => write!(f, "duplicate parameter name `{p}`"),
            Self::InvalidHandoffRoute(msg) => write!(f, "invalid handoff route: {msg}"),
        }
    }
}

impl std::error::Error for RegisterError {}

/// One host-only delegation audit entry recorded on `McpSession` (LLP 1213.002 D3).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AuditEntry {
    pub seq: u64,
    pub delegate_id: String,
    pub operation: String,
    pub kind: String,
    pub outcome: String,
    pub committed: bool,
    pub receipt: Option<String>,
    pub read_count: usize,
    pub changed_rows: usize,
    pub changed_fields: usize,
    pub handoff_url: Option<String>,
}

/// Session-scoped stdio MCP server over one [`AgentManifest`] and [`OperationHost`] (`P12`).
pub struct McpSession<H> {
    manifest: AgentManifest,
    policy: OwnedDelegationPolicy,
    delegate_id: String,
    host: H,
    operations: BTreeMap<String, RegisteredOperation>,
    collection_names: BTreeMap<u16, String>,
    field_names: BTreeMap<(u16, u32), String>,
    initialized: bool,
    commit_epoch: u64,
    consumed_receipts: VecDeque<CommitReceipt>,
    audit_seq: u64,
    audit_log: VecDeque<AuditEntry>,
}

impl<H: OperationHost> McpSession<H> {
    pub fn new(
        manifest: AgentManifest,
        policy: OwnedDelegationPolicy,
        delegate_id: impl Into<String>,
        host: H,
    ) -> Self {
        Self {
            manifest,
            policy,
            delegate_id: delegate_id.into(),
            host,
            operations: BTreeMap::new(),
            collection_names: BTreeMap::new(),
            field_names: BTreeMap::new(),
            initialized: false,
            commit_epoch: 0,
            consumed_receipts: VecDeque::new(),
            audit_seq: 0,
            audit_log: VecDeque::new(),
        }
    }

    pub fn set_collection_name(&mut self, collection: u16, name: impl Into<String>) {
        self.collection_names.insert(collection, name.into());
    }

    pub fn set_field_name(&mut self, collection: u16, field: u32, name: impl Into<String>) {
        self.field_names.insert((collection, field), name.into());
    }

    pub fn register_operation(&mut self, op: RegisteredOperation) -> Result<(), RegisterError> {
        if op.name.trim().is_empty() {
            return Err(RegisterError::EmptyName);
        }
        if self.operations.contains_key(&op.name) {
            return Err(RegisterError::DuplicateName(op.name));
        }
        let expected = op.form.form().params().count();
        if op.param_names.len() != expected {
            return Err(RegisterError::ParamCountMismatch {
                expected,
                found: op.param_names.len(),
            });
        }
        let mut seen = BTreeSet::new();
        for p in &op.param_names {
            if p.trim().is_empty() {
                return Err(RegisterError::InvalidParamName(p.clone()));
            }
            if !seen.insert(p.as_str()) {
                return Err(RegisterError::DuplicateParamName(p.clone()));
            }
        }
        if let Some(route) = &op.handoff_route {
            validate_handoff_route(route, &seen, &self.manifest)?;
        }
        self.operations.insert(op.name.clone(), op);
        Ok(())
    }

    /// Borrow the host-only bounded delegation audit ring (never exposed over MCP `describe`).
    pub fn audit_log(&self) -> &VecDeque<AuditEntry> {
        &self.audit_log
    }

    /// Borrow the underlying host.
    pub fn host(&self) -> &H {
        &self.host
    }

    /// Mutably borrow the underlying host (for tests or host-side updates).
    pub fn host_mut(&mut self) -> &mut H {
        &mut self.host
    }

    /// Monotonic count of committed mutations in this session.
    pub fn commit_epoch(&self) -> u64 {
        self.commit_epoch
    }

    /// Serve newline-delimited JSON-RPC 2.0 / MCP requests with bounded per-line memory
    /// (`MAX_FRAME_BYTES`, LLP 1213.002 D1).
    pub fn serve_stdio<R: BufRead, W: Write>(
        &mut self,
        mut reader: R,
        mut writer: W,
    ) -> io::Result<()> {
        let mut buf = Vec::new();
        loop {
            buf.clear();
            let read = reader
                .by_ref()
                .take((MAX_FRAME_BYTES + 2) as u64)
                .read_until(b'\n', &mut buf)?;
            if read == 0 {
                break;
            }
            let ended_with_newline = buf.last() == Some(&b'\n');
            let content_len = if ended_with_newline {
                let mut len = buf.len() - 1;
                if len > 0 && buf[len - 1] == b'\r' {
                    len -= 1;
                }
                len
            } else {
                buf.len()
            };

            if content_len > MAX_FRAME_BYTES {
                if !ended_with_newline {
                    drain_to_newline(&mut reader)?;
                }
                let err = jsonrpc_error(
                    Value::Null,
                    -32600,
                    &format!("frame exceeds {MAX_FRAME_BYTES} byte limit"),
                );
                writeln!(writer, "{err}")?;
                writer.flush()?;
                continue;
            }

            let line = match core::str::from_utf8(&buf[..content_len]) {
                Ok(s) => s,
                Err(_) => {
                    let err = jsonrpc_error(Value::Null, -32700, "invalid UTF-8 in JSON-RPC frame");
                    writeln!(writer, "{err}")?;
                    writer.flush()?;
                    continue;
                }
            };
            if line.trim().is_empty() {
                continue;
            }
            if let Some(reply) = self.handle_line(line) {
                writeln!(writer, "{reply}")?;
                writer.flush()?;
            }
        }
        Ok(())
    }

    /// Handle a single JSON-RPC 2.0 / MCP request line. Returns `None` for notifications.
    pub fn handle_line(&mut self, line: &str) -> Option<String> {
        if line.len() > MAX_FRAME_BYTES {
            return Some(jsonrpc_error(
                Value::Null,
                -32600,
                &format!("frame exceeds {MAX_FRAME_BYTES} byte limit"),
            ));
        }
        let value: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(err) => {
                return Some(jsonrpc_error(
                    Value::Null,
                    -32700,
                    &format!("parse error: {err}"),
                ));
            }
        };
        let Some(obj) = value.as_object() else {
            return Some(jsonrpc_error(
                Value::Null,
                -32600,
                "JSON-RPC request must be an object",
            ));
        };
        let has_id = obj.contains_key("id");
        let id = obj.get("id").cloned().unwrap_or(Value::Null);
        if has_id && !(id.is_number() || id.is_string() || id.is_null()) {
            return Some(jsonrpc_error(
                Value::Null,
                -32600,
                "JSON-RPC id must be a string, number, or null",
            ));
        }
        if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            return has_id
                .then(|| jsonrpc_error(id, -32600, "missing or invalid jsonrpc version \"2.0\""));
        }
        let Some(method) = obj.get("method").and_then(Value::as_str) else {
            return has_id.then(|| jsonrpc_error(id, -32600, "missing string method"));
        };
        let params = obj.get("params").cloned().unwrap_or(Value::Null);

        // Notifications (absent `id`) never emit a reply.
        if !has_id {
            if method == "notifications/initialized" {
                self.initialized = true;
            }
            return None;
        }

        let response = match method {
            "initialize" => {
                self.initialized = true;
                Ok(json!({
                    "protocolVersion": MCP_PROTOCOL_VERSION,
                    "capabilities": {
                        "tools": {},
                        "resources": {}
                    },
                    "serverInfo": {
                        "name": "exact-agent-mcp",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }))
            }
            "ping" => Ok(json!({})),
            _ if !self.initialized => Err((-32002, "session not initialized".to_string())),
            "tools/list" => Ok(json!({
                "tools": mcp_progressive_tools()
            })),
            "resources/list" => Ok(json!({
                "resources": [
                    {
                        "uri": "exact://manifest",
                        "name": "Agent Manifest",
                        "mimeType": "application/json"
                    },
                    {
                        "uri": "exact://routes",
                        "name": "App Routes",
                        "mimeType": "application/json"
                    }
                ]
            })),
            "resources/read" => self.handle_resource_read(&params),
            "tools/call" => self.handle_tool_call(&params),
            _ => Err((-32601, format!("unknown method `{method}`"))),
        };

        Some(match response {
            Ok(result) => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": result
            })
            .to_string(),
            Err((code, message)) => jsonrpc_error(id, code, &message),
        })
    }

    fn handle_resource_read(&self, params: &Value) -> Result<Value, (i32, String)> {
        let Some(uri) = params
            .as_object()
            .and_then(|o| o.get("uri"))
            .and_then(Value::as_str)
        else {
            return Err((-32602, "resources/read requires string `uri`".into()));
        };
        let text = match uri {
            "exact://manifest" => serde_json::to_string(&self.manifest.to_json())
                .map_err(|e| (-32603, format!("serialize manifest: {e}")))?,
            "exact://routes" => serde_json::to_string(&json!({
                "routes": self.manifest.routes.iter().map(|r| r.to_json()).collect::<Vec<_>>(),
                "query_params": self.manifest.query_params,
            }))
            .map_err(|e| (-32603, format!("serialize routes: {e}")))?,
            _ => return Err((-32002, format!("unknown resource URI `{uri}`"))),
        };
        Ok(json!({
            "contents": [{
                "uri": uri,
                "mimeType": "application/json",
                "text": text
            }]
        }))
    }

    pub(crate) fn record_audit(
        &mut self,
        operation: &str,
        kind: &str,
        outcome: &str,
        committed: bool,
        receipt: Option<String>,
        read_count: usize,
        changed_rows: usize,
        changed_fields: usize,
        handoff_url: Option<String>,
    ) {
        self.audit_seq += 1;
        if self.audit_log.len() == AUDIT_CAP {
            self.audit_log.pop_front();
        }
        self.audit_log.push_back(AuditEntry {
            seq: self.audit_seq,
            delegate_id: self.delegate_id.clone(),
            operation: operation.to_string(),
            kind: kind.to_string(),
            outcome: outcome.to_string(),
            committed,
            receipt,
            read_count,
            changed_rows,
            changed_fields,
            handoff_url,
        });
    }

    pub(crate) fn mark_receipt_consumed(&mut self, receipt: CommitReceipt) {
        if self.consumed_receipts.len() == CONSUMED_RECEIPT_CAP {
            self.consumed_receipts.pop_front();
        }
        self.consumed_receipts.push_back(receipt);
    }

    pub(crate) fn is_receipt_consumed(&self, receipt: CommitReceipt) -> bool {
        self.consumed_receipts.contains(&receipt)
    }
}

fn validate_handoff_route(
    route: &str,
    params: &BTreeSet<&str>,
    manifest: &AgentManifest,
) -> Result<(), RegisterError> {
    if !route.starts_with('/')
        || route.starts_with("//")
        || route.contains("//")
        || route.contains('?')
        || route.contains('#')
        || route.bytes().any(|b| b < 0x20 || b == 0x7f)
    {
        return Err(RegisterError::InvalidHandoffRoute(format!(
            "`{route}` must be a clean normalized path starting with a single `/`"
        )));
    }
    for seg in route.split('/').skip(1) {
        if seg == "." || seg == ".." {
            return Err(RegisterError::InvalidHandoffRoute(format!(
                "`{route}` contains dot segment `{seg}`"
            )));
        }
        if let Some(name) = seg.strip_prefix(':') {
            if name.is_empty() || !params.contains(name) {
                return Err(RegisterError::InvalidHandoffRoute(format!(
                    "route parameter `:{name}` is not declared in operation param_names"
                )));
            }
        }
    }
    if !manifest.routes.is_empty() && !manifest.routes.iter().any(|r| r.pattern == route) {
        return Err(RegisterError::InvalidHandoffRoute(format!(
            "`{route}` is not declared in manifest.routes"
        )));
    }
    Ok(())
}

fn drain_to_newline<R: BufRead>(reader: &mut R) -> io::Result<()> {
    let mut chunk = [0u8; 4096];
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            return Ok(());
        }
        if let Some(pos) = available.iter().position(|&b| b == b'\n') {
            reader.consume(pos + 1);
            return Ok(());
        }
        let n = available.len().min(chunk.len());
        chunk[..n].copy_from_slice(&available[..n]);
        reader.consume(n);
    }
}

fn jsonrpc_error(id: Value, code: i32, message: &str) -> String {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message
        }
    })
    .to_string()
}
