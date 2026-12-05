//! Runtime-only precompiled `.ibc` app carrier shared by core, Apple, and Android sessions
//! (`LLP 1208` S1, P9, P12).
//!
//! Every [`IbexAppCarrier`] instance owns its decoded [`Plan`], verified `.ibc` bytecode,
//! declared source signatures, and [`IbexEngine`] with zero process-wide mutable state and
//! zero compile-time/Oxc dependencies.

use crate::{verify_ibc_bytes, IbexEngine};
use exact_engine_api::{Call, Reply};
use exact_js_api::{BytecodeFormat, CallSignature, CompiledModule, EngineConfig, RuntimeFault};
use exact_js_value::Shape;
use exact_plan::{Plan, TypesId, Value};
use std::collections::BTreeMap;

struct SourceSpec {
    params: Vec<TypesId>,
    signature: CallSignature,
}

/// Session-owned precompiled `.ibc` carrier answering typed [`Plan`] app calls.
pub struct IbexAppCarrier {
    plan: Plan,
    bytecode: CompiledModule,
    sources: BTreeMap<String, SourceSpec>,
    engine: IbexEngine,
    retire_replacements: usize,
}

impl IbexAppCarrier {
    /// Open a carrier from encoded `plan_bytes` and precompiled `ibc_bytes`.
    pub fn from_bytes(
        plan_bytes: &[u8],
        ibc_bytes: Vec<u8>,
        config: EngineConfig,
    ) -> Result<Self, String> {
        let plan = Plan::decode(plan_bytes).map_err(|e| format!("decode app plan: {e}"))?;
        Self::from_plan(plan, ibc_bytes, config)
    }

    /// Open a carrier from a decoded [`Plan`] and precompiled `ibc_bytes`.
    pub fn from_plan(plan: Plan, ibc_bytes: Vec<u8>, config: EngineConfig) -> Result<Self, String> {
        verify_ibc_bytes(&ibc_bytes).map_err(|e| e.to_string())?;
        let mut sources = BTreeMap::new();
        for row in &plan.sources {
            let name = plan.str(row.name);
            if exact_plan::runner_owned_source(name)
                || plan.module_named(name).is_some()
                || plan.fetch_named(name).is_some()
            {
                continue;
            }
            let start = row.params.start as usize;
            let end = start + row.params.len as usize;
            let params: Vec<_> = plan
                .source_params
                .get(start..end)
                .ok_or("app.ts source parameters run past the plan table. Rebuild the app.")?
                .iter()
                .map(|param| param.ty)
                .collect();
            let args = params
                .iter()
                .map(|&ty| Shape::from_plan(&plan, ty))
                .collect::<Result<Vec<_>, _>>()?;
            let result = Some(Shape::from_plan(&plan, row.ty)?);
            sources.insert(
                name.to_owned(),
                SourceSpec {
                    params,
                    signature: CallSignature { args, result },
                },
            );
        }
        let engine = IbexEngine::new(config).map_err(|e| e.to_string())?;
        let bytecode = CompiledModule {
            name: "app.ibc".into(),
            format: BytecodeFormat::Ibex,
            bytes: ibc_bytes,
        };
        Ok(Self {
            plan,
            bytecode,
            sources,
            engine,
            retire_replacements: 0,
        })
    }

    /// Number of times a retired runtime was replaced before an invocation.
    pub fn retire_replacements(&self) -> usize {
        self.retire_replacements
    }

    /// Borrow the underlying [`IbexEngine`].
    pub fn engine(&self) -> &IbexEngine {
        &self.engine
    }

    /// Mutably borrow the underlying [`IbexEngine`] (e.g. to configure clock or diagnostics).
    pub fn engine_mut(&mut self) -> &mut IbexEngine {
        &mut self.engine
    }

    /// Names of declared app sources served by this carrier.
    pub fn source_names(&self) -> impl Iterator<Item = &str> {
        self.sources.keys().map(String::as_str)
    }

    /// Execute one app source call from canonical encoded `exact_plan::Value::List` bytes.
    /// Returns `(reply_bytes, replaced_retired_runtime)`.
    pub fn invoke_bytes(
        &mut self,
        source_name: &str,
        args_bytes: &[u8],
    ) -> Result<(Vec<u8>, bool), RuntimeFault> {
        let source = self
            .sources
            .get(source_name)
            .ok_or_else(|| RuntimeFault::UnknownExport {
                name: source_name.to_owned(),
            })?;
        let args = match Value::from_bytes(args_bytes) {
            Ok(Value::List(args)) if args.len() == source.params.len() => args,
            _ => {
                return Err(RuntimeFault::BadArguments {
                    detail: format!("pass one plan list with {} arguments", source.params.len()),
                });
            }
        };
        for (index, (arg, ty)) in args.iter().zip(&source.params).enumerate() {
            if !arg.conforms(&self.plan, *ty) {
                return Err(RuntimeFault::BadArguments {
                    detail: format!("argument {} must match its declared plan type", index + 1),
                });
            }
        }
        let replaced = self.engine.replace_retired_runtime();
        if replaced {
            self.retire_replacements += 1;
        }
        // A shape failure reaches the session door as an invalid plan value so it spends the ticket.
        let outcome = self.engine.call_with_shape_refusal(
            &self.bytecode,
            source_name,
            &args,
            Some(&source.signature),
            |_| Ok(Vec::new()),
        )?;
        Ok((outcome.value_bytes, replaced))
    }

    /// Answer an app source call as an [`exact_engine_api::Reply`].
    pub fn call_reply(&mut self, source: &str, args_bytes: &[u8]) -> Reply {
        Reply::Called(
            self.invoke_bytes(source, args_bytes)
                .map(|(bytes, _)| bytes)
                .map_err(|fault| fault.to_call_failure(source)),
        )
    }

    /// Answer an [`exact_engine_api::Call`] directly as a [`Reply`].
    pub fn answer<C>(&mut self, call: &Call<C>) -> Reply {
        self.call_reply(&call.source, &call.args)
    }
}
