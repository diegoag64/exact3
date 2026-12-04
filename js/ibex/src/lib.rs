//! Pure-Rust JavaScript engine adapter (`ibex3`, LLP 1189) behind [`exact_js_api::JsEngine`].
//!
//! Replaces Hermes on iOS, macOS, and other native targets with zero C++ dependencies,
//! deterministic fuel budgets, paged heap caps, and direct `exact_plan::Value` crossing.
#![forbid(unsafe_code)]

use exact_engine_api::{Call, Reply};
use exact_js_api::{
    BytecodeFormat, CallOutcome as ApiCallOutcome, CallSignature, CompiledModule, EngineConfig,
    JsEngine, RuntimeFault, StatelessDispatcher,
};
use exact_js_syntax::{Mode, Options};
use exact_js_value::Shape;
use exact_js_vm::Realm;
use exact_js_vm_api::{
    platform::Operation, CallOutcome, Failure, Host, HostArg, HostValue, JsRealm, LimitKind,
    Limits, RequestId, SessionInputs,
};
use exact_plan::{Plan, Value};
use std::collections::BTreeMap;

/// Fuel steps granted per millisecond of configured `runaway_timeout_ms`.
const FUEL_PER_MS: u64 = 5_000;
/// Minimum call fuel even for tight timeout tests.
const MIN_CALL_FUEL: u64 = 5_000;

struct StatelessHost {
    console_lines: Vec<String>,
    entropy_draws: u64,
}

impl StatelessHost {
    fn new() -> Self {
        Self {
            console_lines: Vec::new(),
            entropy_draws: 0,
        }
    }
}

impl Host for StatelessHost {
    fn post(&mut self, _request: RequestId, _op: u32, _args: Vec<HostArg>) {}

    fn call_sync(&mut self, op: u32, args: Vec<HostArg>) -> Result<HostValue, String> {
        if op == Operation::ConsoleWrite as u32 {
            let line = args
                .into_iter()
                .map(|arg| match arg {
                    HostValue::String(s) => s,
                    HostValue::Number(n) => format!("{n}"),
                    HostValue::Bool(b) => format!("{b}"),
                    HostValue::Null => "null".into(),
                    HostValue::Undefined => "undefined".into(),
                    other => format!("{other:?}"),
                })
                .collect::<Vec<_>>()
                .join(" ");
            self.console_lines.push(line);
            return Ok(HostValue::Undefined);
        }
        Err(format!("stateless v1 call refused host op {op}"))
    }
}

/// Pure-Rust `ibex3` engine implementing [`JsEngine`] for native iOS/macOS hosts.
pub struct IbexEngine {
    config: EngineConfig,
    retired_fault: Option<String>,
    last_fuel_spent: u64,
    last_charged_bytes: usize,
}

impl IbexEngine {
    /// Creates a new `ibex3` engine with `config`.
    pub fn new(config: EngineConfig) -> Result<Self, RuntimeFault> {
        Ok(Self {
            config,
            retired_fault: None,
            last_fuel_spent: 0,
            last_charged_bytes: 0,
        })
    }

    /// Fuel spent by the most recent call.
    pub fn last_fuel_spent(&self) -> u64 {
        self.last_fuel_spent
    }

    /// Heap bytes charged by the most recent call.
    pub fn last_charged_bytes(&self) -> usize {
        self.last_charged_bytes
    }

    fn limits(&self) -> Limits {
        let fuel = self
            .config
            .runaway_timeout_ms
            .saturating_mul(FUEL_PER_MS)
            .max(MIN_CALL_FUEL);
        Limits {
            heap_bytes: self.config.memory_limit_bytes,
            call_fuel: fuel,
            task_fuel: fuel / 4,
            snapshot_holder_bytes: self.config.memory_limit_bytes,
        }
    }

    fn session_inputs(&self) -> SessionInputs {
        let mut seed = [0u8; 32];
        if let Some(s) = self.config.agent_seed {
            let bytes = s.to_le_bytes();
            for chunk in seed.chunks_exact_mut(8) {
                chunk.copy_from_slice(&bytes);
            }
        }
        SessionInputs {
            random_seed: seed,
            ..SessionInputs::default()
        }
    }

    fn retire(&mut self, fault: RuntimeFault) -> RuntimeFault {
        if fault.retires_vm() {
            self.retired_fault = Some(fault.to_string());
        }
        fault
    }
}

fn infer_shape(value: &Value) -> Shape {
    match value {
        Value::Unit => Shape::Unit,
        Value::Bool(_) => Shape::Bool,
        Value::Number(_) => Shape::Number,
        v if v.as_str().is_some() => Shape::String,
        Value::Option(inner) => match inner {
            Some(v) => Shape::Option(Box::new(infer_shape(v))),
            None => Shape::Option(Box::new(Shape::Unit)),
        },
        Value::List(items) => match items.first() {
            Some(first) => Shape::List(Box::new(infer_shape(first))),
            None => Shape::List(Box::new(Shape::Unit)),
        },
        Value::Record(fields) => Shape::Record(
            fields
                .iter()
                .enumerate()
                .map(|(i, v)| (format!("f{i}"), infer_shape(v)))
                .collect(),
        ),
        _ => Shape::Unit,
    }
}

impl JsEngine for IbexEngine {
    fn format(&self) -> BytecodeFormat {
        BytecodeFormat::Ibex
    }

    fn config(&self) -> &EngineConfig {
        &self.config
    }

    fn compile_module(
        &self,
        module_name: &str,
        source: &str,
    ) -> Result<CompiledModule, RuntimeFault> {
        let hir = exact_js_syntax::parse(source, Mode::TypeScript, &Options::default()).map_err(
            |diags| RuntimeFault::InvalidBytecode {
                detail: diags
                    .into_iter()
                    .map(|d| format!("{}: {}", d.code, d.message))
                    .collect::<Vec<_>>()
                    .join("; "),
            },
        )?;
        let artifact = exact_js_compile::compile_artifact(&hir).map_err(|diags| {
            RuntimeFault::InvalidBytecode {
                detail: diags
                    .into_iter()
                    .map(|d| format!("{}: {}", d.code, d.message))
                    .collect::<Vec<_>>()
                    .join("; "),
            }
        })?;
        let bytes = artifact.encode();
        Realm::verify_bytecode(&bytes).map_err(|refusal| RuntimeFault::InvalidBytecode {
            detail: format!("{}: {}", refusal.code, refusal.message),
        })?;
        Ok(CompiledModule {
            name: module_name.to_string(),
            format: BytecodeFormat::Ibex,
            bytes,
        })
    }

    fn call_stateless(
        &mut self,
        module: &CompiledModule,
        export: &str,
        args: &[Value],
        signature: Option<&CallSignature>,
    ) -> Result<ApiCallOutcome, RuntimeFault> {
        if let Some(prior) = &self.retired_fault {
            return Err(RuntimeFault::EngineRetired {
                prior_fault: prior.clone(),
            });
        }
        if module.format != BytecodeFormat::Ibex {
            return Err(RuntimeFault::InvalidBytecode {
                detail: format!("expected Ibex bytecode, got {:?}", module.format),
            });
        }
        let verified = Realm::verify_bytecode(&module.bytes).map_err(|refusal| {
            RuntimeFault::InvalidBytecode {
                detail: format!("{}: {}", refusal.code, refusal.message),
            }
        })?;
        let mut realm = Realm::new(self.limits(), self.session_inputs());
        if let Err(failure) = realm.load(verified) {
            return Err(self.map_failure(export, failure));
        }

        let arg_shapes: Vec<Shape> = match signature {
            Some(sig) if sig.args.len() == args.len() => sig.args.clone(),
            Some(sig) => {
                return Err(RuntimeFault::BadArguments {
                    detail: format!(
                        "expected {} arguments for `{export}`, got {}",
                        sig.args.len(),
                        args.len()
                    ),
                });
            }
            None => args.iter().map(infer_shape).collect(),
        };
        let answer_shape = signature
            .and_then(|s| s.result.clone())
            .unwrap_or(Shape::Unit);

        let mut host = StatelessHost::new();
        let outcome = realm.start_call(export, args, &arg_shapes, &answer_shape, &mut host);
        self.last_fuel_spent = realm.fuel_spent();
        self.last_charged_bytes = realm.charged_bytes();

        match outcome {
            CallOutcome::Settled(Ok(value)) => Ok(ApiCallOutcome {
                value_bytes: value.to_bytes(),
                entropy_draws: host.entropy_draws,
                console_lines: host.console_lines,
                engine_crossings: 1,
            }),
            CallOutcome::Settled(Err(failure)) => Err(self.map_failure(export, failure)),
            CallOutcome::Pending(_) => Err(RuntimeFault::UnsettledMicrotask {
                detail: format!("export `{export}` returned an unsettled Promise"),
            }),
        }
    }

    fn is_retired(&self) -> bool {
        self.retired_fault.is_some()
    }

    fn live_vm_count(&self) -> usize {
        // Stateless fresh realm per call: 0 retained idle VMs.
        0
    }
}

impl IbexEngine {
    fn map_failure(&mut self, export: &str, failure: Failure) -> RuntimeFault {
        match failure {
            Failure::Limit(LimitKind::Heap) => self.retire(RuntimeFault::MemoryLimitExceeded {
                limit_bytes: self.config.memory_limit_bytes,
            }),
            Failure::Limit(LimitKind::Fuel | LimitKind::WallBackstop) => {
                self.retire(RuntimeFault::TurnTimeout {
                    timeout_ms: self.config.runaway_timeout_ms,
                })
            }
            Failure::Refused(refusal) => {
                if refusal.code.eq_ignore_ascii_case("Export")
                    || refusal.message.to_ascii_lowercase().contains("export")
                {
                    RuntimeFault::UnknownExport {
                        name: export.to_string(),
                    }
                } else {
                    RuntimeFault::RuntimeError {
                        detail: format!("{}: {}", refusal.code, refusal.message),
                    }
                }
            }
            Failure::Thrown(thrown) => RuntimeFault::RuntimeError {
                detail: thrown.text,
            },
        }
    }
}

/// Extracts typed [`CallSignature`]s for every declared source in `plan` so
/// `ibex3` validates argument and return shapes automatically from the Contract plan.
pub fn signatures_from_plan(plan: &Plan) -> Result<BTreeMap<String, CallSignature>, RuntimeFault> {
    let mut out = BTreeMap::new();
    for source in &plan.sources {
        let name = plan.str(source.name);
        if name.starts_with("exact") {
            continue;
        }
        let mut args = Vec::with_capacity(source.params.len as usize);
        for param_id in source.params.iter() {
            let ty = plan.source_param(param_id).ty;
            let shape =
                Shape::from_plan(plan, ty).map_err(|detail| RuntimeFault::RuntimeError {
                    detail: format!("{name}: param shape: {detail}"),
                })?;
            args.push(shape);
        }
        let result =
            Shape::from_plan(plan, source.ty).map_err(|detail| RuntimeFault::RuntimeError {
                detail: format!("{name}: return shape: {detail}"),
            })?;
        out.insert(
            name.to_string(),
            CallSignature {
                args,
                result: Some(result),
            },
        );
    }
    Ok(out)
}

type IbexFactory = fn(&EngineConfig) -> Result<IbexEngine, RuntimeFault>;

/// High-level pure-Rust `ibex3` runtime for iOS/macOS hosts (replaces Hermes):
/// compiles or loads AOT `.ibex` bytecode and answers both direct [`Value`] calls
/// and [`exact_engine_api::Call`] requests via [`StatelessDispatcher`].
pub struct IbexRuntime {
    dispatcher: StatelessDispatcher<IbexEngine, IbexFactory>,
    bytecode: Vec<u8>,
}

fn make_ibex_engine(cfg: &EngineConfig) -> Result<IbexEngine, RuntimeFault> {
    IbexEngine::new(cfg.clone())
}

impl IbexRuntime {
    /// Compiles TypeScript/ES module `source` to verified `BytecodeFormat::Ibex`
    /// bytecode using signatures derived automatically from `plan`.
    pub fn from_source_with_plan(
        name: &str,
        source: &str,
        plan: &Plan,
        config: EngineConfig,
    ) -> Result<Self, RuntimeFault> {
        let signatures = signatures_from_plan(plan)?;
        Self::from_source(name, source, signatures, config)
    }

    /// Compiles TypeScript/ES module `source` to verified `BytecodeFormat::Ibex` bytecode.
    pub fn from_source(
        name: &str,
        source: &str,
        signatures: BTreeMap<String, CallSignature>,
        config: EngineConfig,
    ) -> Result<Self, RuntimeFault> {
        let compiler = IbexEngine::new(config.clone())?;
        let module = compiler.compile_module(name, source)?;
        let bytecode = module.bytes.clone();
        let dispatcher = StatelessDispatcher::new(
            config,
            make_ibex_engine as fn(&EngineConfig) -> Result<IbexEngine, RuntimeFault>,
            module,
            signatures,
        )?;
        Ok(Self {
            dispatcher,
            bytecode,
        })
    }

    /// Boots directly from precompiled AOT `.ibex` bytecode with zero parse/compile cost.
    pub fn from_bytecode(
        name: &str,
        bytes: Vec<u8>,
        signatures: BTreeMap<String, CallSignature>,
        config: EngineConfig,
    ) -> Result<Self, RuntimeFault> {
        Realm::verify_bytecode(&bytes).map_err(|detail| RuntimeFault::InvalidBytecode {
            detail: format!("ibex verify {name}: {detail:?}"),
        })?;
        let module = CompiledModule {
            name: name.to_string(),
            format: BytecodeFormat::Ibex,
            bytes: bytes.clone(),
        };
        let dispatcher = StatelessDispatcher::new(
            config,
            make_ibex_engine as fn(&EngineConfig) -> Result<IbexEngine, RuntimeFault>,
            module,
            signatures,
        )?;
        Ok(Self {
            dispatcher,
            bytecode: bytes,
        })
    }

    /// Raw verified `BytecodeFormat::Ibex` bytes (suitable for AOT bundle embedding).
    pub fn bytecode(&self) -> &[u8] {
        &self.bytecode
    }

    /// Answers an [`exact_engine_api::Call`] on the pure-Rust `ibex3` VM.
    pub fn answer<C>(&mut self, call: &Call<C>) -> Reply {
        self.dispatcher.answer(call)
    }

    /// Invokes exported function `source` directly with typed `exact_plan::Value` arguments.
    pub fn call(&mut self, source: &str, args: &[Value]) -> Result<Value, RuntimeFault> {
        let call = Call {
            capability: (),
            target: source.to_string(),
            source: source.to_string(),
            args: Value::list(args.to_vec()).to_bytes(),
        };
        match self.dispatcher.answer(&call) {
            Reply::Called(Ok(bytes)) => {
                Value::from_bytes(&bytes).map_err(|e| RuntimeFault::RuntimeError {
                    detail: format!("decode answer for `{source}`: {e:?}"),
                })
            }
            Reply::Called(Err(failure)) => Err(RuntimeFault::RuntimeError {
                detail: failure.message,
            }),
            other => Err(RuntimeFault::RuntimeError {
                detail: format!("unexpected reply for `{source}`: {other:?}"),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aot_ibex_bytecode_round_trips_through_ibex_runtime() {
        let mut signatures = BTreeMap::new();
        signatures.insert(
            "doubleScore".into(),
            CallSignature {
                args: vec![Shape::Number],
                result: Some(Shape::Number),
            },
        );
        let aot = IbexRuntime::from_source(
            "game_logic",
            "export function doubleScore(n: number): number { return n * 2 + 1; }",
            signatures.clone(),
            EngineConfig::default(),
        )
        .expect("compiles TS to Ibex bytecode");
        let bytes = aot.bytecode().to_vec();
        assert!(!bytes.is_empty());

        // Boot a second runtime directly from AOT bytecode (zero parsing/compilation).
        let mut loaded =
            IbexRuntime::from_bytecode("game_logic", bytes, signatures, EngineConfig::default())
                .expect("loads verified AOT Ibex bytecode");
        let val = loaded.call("doubleScore", &[Value::Number(21.0)]).unwrap();
        assert_eq!(val, Value::Number(43.0));
    }

    #[test]
    fn compiles_and_runs_stateless_module_calls_via_dispatcher() {
        let config = EngineConfig::default();
        let engine = IbexEngine::new(config.clone()).unwrap();
        let module = engine
            .compile_module(
                "math",
                r#"
                export function score(a, b) {
                    return { total: a + b, bonus: (a + b) * 2 };
                }
                export function greet(name) {
                    return "Hello, " + name + "!";
                }
                "#,
            )
            .expect("compiles to Ibex bytecode");
        assert_eq!(module.format, BytecodeFormat::Ibex);

        let mut signatures = BTreeMap::new();
        let score_shape = Shape::Record(vec![
            ("total".into(), Shape::Number),
            ("bonus".into(), Shape::Number),
        ]);
        signatures.insert(
            "score".into(),
            CallSignature {
                args: vec![Shape::Number, Shape::Number],
                result: Some(score_shape),
            },
        );
        signatures.insert(
            "greet".into(),
            CallSignature {
                args: vec![Shape::String],
                result: Some(Shape::String),
            },
        );

        let mut dispatcher = StatelessDispatcher::new(
            config,
            |cfg| IbexEngine::new(cfg.clone()),
            module,
            signatures,
        )
        .unwrap();

        let call = Call {
            capability: (),
            target: "score".into(),
            source: "score".into(),
            args: Value::list(vec![Value::Number(15.0), Value::Number(27.0)]).to_bytes(),
        };
        let Reply::Called(Ok(bytes)) = dispatcher.answer(&call) else {
            panic!("expected Called(Ok)");
        };
        let val = Value::from_bytes(&bytes).unwrap();
        assert_eq!(
            val,
            Value::record(vec![Value::Number(42.0), Value::Number(84.0)])
        );

        let greet = Call {
            capability: (),
            target: "greet".into(),
            source: "greet".into(),
            args: Value::list(vec![Value::str("Plant Life")]).to_bytes(),
        };
        let Reply::Called(Ok(bytes)) = dispatcher.answer(&greet) else {
            panic!("expected Called(Ok)");
        };
        assert_eq!(
            Value::from_bytes(&bytes).unwrap(),
            Value::str("Hello, Plant Life!")
        );
    }

    #[test]
    fn enforces_fuel_cutoff_and_oom_containment_with_clean_replacement() {
        let tight = EngineConfig {
            memory_limit_bytes: 2 * 1024 * 1024,
            runaway_timeout_ms: 5,
            ..EngineConfig::default()
        };
        let mut engine = IbexEngine::new(tight.clone()).unwrap();
        let module = engine
            .compile_module(
                "hazards",
                r#"
                export function spin() { while (true) {} }
                export function blowUp() {
                    let s = "aaaaaaaaaaaaaaaa";
                    for (let i = 0; i < 30; i++) { s = s + s; }
                    return s.length;
                }
                export function ok(x) { return x + 1; }
                "#,
            )
            .unwrap();

        let sig_num = CallSignature {
            args: vec![],
            result: Some(Shape::Number),
        };
        let err = engine
            .call_stateless(&module, "spin", &[], Some(&sig_num))
            .unwrap_err();
        assert!(matches!(err, RuntimeFault::TurnTimeout { .. }), "{err:?}");
        assert!(engine.is_retired());

        let mut oom_engine = IbexEngine::new(tight).unwrap();
        let err = oom_engine
            .call_stateless(&module, "blowUp", &[], Some(&sig_num))
            .unwrap_err();
        assert!(
            matches!(
                err,
                RuntimeFault::MemoryLimitExceeded { .. } | RuntimeFault::TurnTimeout { .. }
            ),
            "{err:?}"
        );
        assert!(oom_engine.is_retired());

        // Missing export does not retire the engine.
        let mut healthy = IbexEngine::new(EngineConfig::default()).unwrap();
        let err = healthy
            .call_stateless(&module, "missingExport", &[], None)
            .unwrap_err();
        assert!(matches!(err, RuntimeFault::UnknownExport { .. }), "{err:?}");
        assert!(!healthy.is_retired());
    }
}
