//! `@exact/language-model`: Shared Rust on-device LLM state, cyclic-`$ref`-safe JSON Schema
//! resolver, `LosslessStream` streaming token deltas, and scoped E4 tool-call callbacks
//! (replacing triplicated Swift/Kotlin/JS logic and 100 ms polling; LLP 1172.008.000 §3.7).
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use exact_module_door::streams::LosslessStream;
use exact_module_doubles::{L1Reducer, ReducerEffect, ReducerInput, ReducerState, StepEnv};
use exact_module_schema::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};
use std::collections::BTreeSet;

pub const PACKAGE_ID: &str = "@exact/language-model";
pub const MAX_SCHEMA_DEPTH: usize = 32;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolDecl {
    pub name: String,
    pub description: String,
    pub parameters_schema: Json,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenDelta {
    pub seq: u64,
    pub text: String,
    pub done: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LanguageModelError {
    Destroyed,
    Busy,
    CyclicSchemaRef(String),
    SchemaDepthExceeded,
    UnresolvedSchemaRef(String),
    InvalidToolName(String),
}

/// Validates a structured-output or tool JSON Schema, breaking cyclic `$ref` chains
/// cleanly with `CyclicSchemaRef` instead of overflowing the stack (LLP 1172.008.000 §3.7).
pub fn validate_tool_json_schema(root: &Json) -> Result<(), LanguageModelError> {
    let mut visiting = BTreeSet::new();
    walk_schema(root, root, &mut visiting, 0)
}

fn walk_schema(
    root: &Json,
    node: &Json,
    visiting: &mut BTreeSet<String>,
    depth: usize,
) -> Result<(), LanguageModelError> {
    if depth > MAX_SCHEMA_DEPTH {
        return Err(LanguageModelError::SchemaDepthExceeded);
    }
    let Some(obj) = node.as_object() else {
        return Ok(());
    };
    if let Some(ref_str) = obj.get("$ref").and_then(|v| v.as_str()) {
        if !visiting.insert(ref_str.to_string()) {
            return Err(LanguageModelError::CyclicSchemaRef(ref_str.into()));
        }
        let target = resolve_json_pointer(root, ref_str)
            .ok_or_else(|| LanguageModelError::UnresolvedSchemaRef(ref_str.into()))?;
        let res = walk_schema(root, target, visiting, depth + 1);
        visiting.remove(ref_str);
        return res;
    }
    for (k, v) in obj {
        if k == "$defs" || k == "definitions" {
            continue;
        }
        match v {
            Json::Object(_) => walk_schema(root, v, visiting, depth + 1)?,
            Json::Array(arr) => {
                for item in arr {
                    walk_schema(root, item, visiting, depth + 1)?;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn resolve_json_pointer<'a>(root: &'a Json, reference: &str) -> Option<&'a Json> {
    let pointer = reference.strip_prefix('#')?;
    if pointer.is_empty() {
        return Some(root);
    }
    let mut cur = root;
    for raw_seg in pointer.strip_prefix('/')?.split('/') {
        let seg = raw_seg.replace("~1", "/").replace("~0", "~");
        cur = cur.get(&seg)?;
    }
    Some(cur)
}

/// Shared Rust LLM session owning tools (preserved on Web/Apple/Android), serialized
/// generation queue (preventing mid-stream wipe races), and lossless delta stream.
pub struct LanguageModelSession {
    destroyed: bool,
    generating: bool,
    tools: Vec<ToolDecl>,
    deltas: LosslessStream<TokenDelta>,
    next_seq: u64,
}

impl Default for LanguageModelSession {
    fn default() -> Self {
        Self {
            destroyed: false,
            generating: false,
            tools: Vec::new(),
            deltas: LosslessStream::new(512),
            next_seq: 0,
        }
    }
}

impl LanguageModelSession {
    pub fn register_tool(&mut self, tool: ToolDecl) -> Result<(), LanguageModelError> {
        if self.destroyed {
            return Err(LanguageModelError::Destroyed);
        }
        if tool.name.trim().is_empty()
            || !tool
                .name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        {
            return Err(LanguageModelError::InvalidToolName(tool.name));
        }
        validate_tool_json_schema(&tool.parameters_schema)?;
        self.tools.push(tool);
        Ok(())
    }

    pub fn tools(&self) -> &[ToolDecl] {
        &self.tools
    }

    pub fn begin_generation(&mut self) -> Result<(), LanguageModelError> {
        if self.destroyed {
            return Err(LanguageModelError::Destroyed);
        }
        if self.generating {
            return Err(LanguageModelError::Busy);
        }
        self.generating = true;
        Ok(())
    }

    pub fn push_delta(&mut self, text: &str, done: bool) -> Result<(), LanguageModelError> {
        if self.destroyed {
            return Err(LanguageModelError::Destroyed);
        }
        self.next_seq += 1;
        let _ = self.deltas.push(TokenDelta {
            seq: self.next_seq,
            text: text.into(),
            done,
        });
        if done {
            self.generating = false;
        }
        Ok(())
    }

    pub fn drain_deltas(&mut self) -> Vec<TokenDelta> {
        let mut out = Vec::new();
        let _ = self.deltas.drain_batch(512, |b| {
            out.extend_from_slice(b);
            Ok(())
        });
        out
    }

    pub fn destroy(&mut self) {
        self.destroyed = true;
        self.generating = false;
        self.deltas.end_clean();
    }
}

pub fn schema() -> ModuleSchema {
    ModuleSchema {
        package_id: PACKAGE_ID.into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "On-device language model over one shared Rust core with lossless streaming and tool callbacks."
            .into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![ShapeDecl {
            name: "TokenDelta".into(),
            fields: vec![
                FieldDecl {
                    name: "text".into(),
                    ty: TypeRef::String {
                        max_bytes: Some(4096),
                    },
                    optional: false,
                    doc: "Incremental output token chunk.".into(),
                },
                FieldDecl {
                    name: "done".into(),
                    ty: TypeRef::Bool,
                    optional: false,
                    doc: "True on final delta.".into(),
                },
            ],
            doc: "Streaming language-model token delta.".into(),
        }],
        enums: vec![],
        slices: vec![SliceDecl {
            name: "core".into(),
            link_unit: "exact_pkg_language_model_core".into(),
            shared_rust_core: Some("exact-pkg-language-model".into()),
            host_services: vec![],
            grants: vec![],
            contributions: vec![],
            required_config_keys: vec![],
            doc: "On-device generation, structured JSON schema validation, and tool callbacks."
                .into(),
        }],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: vec![Target::Ios, Target::Macos, Target::Android, Target::Web],
            targets: vec![
                supported(Target::Ios, "FoundationModelsSpi"),
                supported(Target::Macos, "FoundationModelsSpi"),
                supported(Target::Android, "AndroidAiCoreSpi"),
                supported(Target::Web, "WebPromptApiSpi"),
                refused(Target::Tvos, "On-device language model is unavailable on tvOS."),
                refused(Target::Linux, "No standard OS on-device LLM service on Linux."),
                refused(Target::Windows, "On-device Windows AI runtime requires Copilot+ NPU."),
            ],
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![OperationDecl {
            name: "respond".into(),
            slice: "core".into(),
            affinity: ExecutionAffinity::Pool,
            sync_from_owner: false,
            args: vec![FieldDecl {
                name: "prompt".into(),
                ty: TypeRef::String {
                    max_bytes: Some(65536),
                },
                optional: false,
                doc: "User prompt string.".into(),
            }],
            result: TypeRef::String {
                max_bytes: Some(65536),
            },
            errors: vec!["Busy".into(), "CyclicSchemaRef".into()],
            resources: vec![ResourceKey::new(PACKAGE_ID, "inference")],
            coordinators: vec![],
            contention: ContentionPolicy::Queue,
            retain_lease_across_callbacks: true,
            callbacks: vec![CallbackDecl {
                name: "invokeTool".into(),
                args: vec![FieldDecl {
                    name: "name".into(),
                    ty: TypeRef::String {
                        max_bytes: Some(128),
                    },
                    optional: false,
                    doc: "Tool name requested by the model.".into(),
                }],
                result: TypeRef::String {
                    max_bytes: Some(16384),
                },
                budget_ms: 5_000,
                allowed_reentrant_ops: vec![],
            }],
            durable: None,
            grants: vec![],
            requires_user_activation: false,
            requires_foreground: false,
            doc: "Run on-device inference with streaming deltas and tool callbacks.".into(),
        }],
        published_values: vec![],
        streams: vec![StreamDecl {
            name: "deltas".into(),
            slice: "core".into(),
            item: TypeRef::Named {
                name: "TokenDelta".into(),
            },
            contract: StreamContract::Lossless { capacity: 512 },
            grants: vec![],
            doc: "Ordered lossless token delta stream.".into(),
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
pub struct LanguageModelReducer;

impl L1Reducer for LanguageModelReducer {
    fn initial_state(&self) -> ReducerState {
        ReducerState {
            session: json!({ "turns": 0 }),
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
            if operation == "respond" {
                let n = next.session["turns"].as_u64().unwrap_or(0) + 1;
                next.session["turns"] = json!(n);
                let prompt = args.get("prompt").and_then(|v| v.as_str()).unwrap_or("");
                return (
                    next,
                    vec![
                        ReducerEffect::EmitStream {
                            stream_name: "deltas".into(),
                            item: json!({ "text": format!("reply:{prompt}"), "done": true }),
                        },
                        ReducerEffect::Reply {
                            request_id: *request_id,
                            result: Ok(json!(format!("reply:{prompt}"))),
                        },
                    ],
                );
            }
        }
        (next, vec![])
    }
}
