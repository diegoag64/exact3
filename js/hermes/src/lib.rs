//! Thin Hermes v1 stateless native JavaScript engine implementing
//! `exact_js_api::JsEngine` (LLP 1198 D3, D5).
//!
//! Enforces every v1 containment and isolation invariant:
//! - Fresh isolated `HermesRuntime` per stateless call initialized from precompiled
//!   `.hbc` bytecode (`prelude.hbc` + `module.hbc`) with `InitHeapSize` clamped to
//!   `min(max_heap, 4 MiB)`, frozen shared intrinsic prototypes, extensible `globalThis`,
//!   and `HermesInternal` hidden from user JS.
//! - Unforgeable native `JSOutOfMemoryError` covering BOTH JS heap objects AND
//!   cumulative external/carrier `ArrayBuffer` backing stores via
//!   `js/hermes-sys/patches/external-memory-cap.patch` (never spoofable via `throw`).
//! - Watchdog thread calling `asyncTriggerTimeout()` with immediate engine retirement
//!   (`live_vm_count() == 0`).
//! - ES2023+ compliance via `hermesc -Xes6-block-scoping` + `js/prelude` shims.
//! - Session-owned `exact_data::crypto::AgentStream` (`"typescript"` label).

mod host;
mod lower;
mod wire;

use crate::host::{CallHostState, SessionCrypto};
use crate::lower::{compile_script_to_hbc, wrap_module_for_hermes};
use crate::wire::{decode_value, encode_args};
use exact_hermes_sys::{
    exact_hermes_call_export, exact_hermes_call_with_detached_buffer, exact_hermes_create,
    exact_hermes_destroy, exact_hermes_eval_hbc, exact_hermes_push_carrier_buffers,
    exact_hermes_run_prelude, exact_hermes_trigger_timeout, ExactBytesOut, ExactHermesRt,
    EXACT_HERMES_JS_ERROR, EXACT_HERMES_OK, EXACT_HERMES_OOM, EXACT_HERMES_TIMEOUT,
    EXACT_HERMES_UNKNOWN_EXPORT, EXACT_HERMES_UNSETTLED_PROMISE,
};
use exact_js_api::{
    BytecodeFormat, CallOutcome, CallSignature, CompiledModule, EngineConfig, JsEngine,
    RuntimeFault,
};
pub use exact_js_prelude::check_forbidden_globals;
use exact_js_prelude::V1_PRELUDE_JS;
use exact_plan::Value;
use std::ffi::{c_char, CStr, CString};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Condvar, Mutex,
};
use std::time::Duration;

struct RtPtr(*mut ExactHermesRt);
unsafe impl Send for RtPtr {}

struct Watchdog {
    done: Arc<(Mutex<bool>, Condvar)>,
    timed_out: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl Watchdog {
    fn start(rt: *mut ExactHermesRt, timeout_ms: u64) -> Self {
        let done = Arc::new((Mutex::new(false), Condvar::new()));
        let timed_out = Arc::new(AtomicBool::new(false));
        let handle = if timeout_ms == 0 {
            None
        } else {
            let done_c = Arc::clone(&done);
            let timed_out_c = Arc::clone(&timed_out);
            let ptr = RtPtr(rt);
            Some(std::thread::spawn(move || {
                let ptr = ptr;
                let (lock, cv) = &*done_c;
                let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                if *guard {
                    return;
                }
                let (guard, res) = cv
                    .wait_timeout(guard, Duration::from_millis(timeout_ms))
                    .unwrap_or_else(|e| e.into_inner());
                if !*guard && res.timed_out() {
                    timed_out_c.store(true, Ordering::Release);
                    unsafe { exact_hermes_trigger_timeout(ptr.0) };
                }
            }))
        };
        Self {
            done,
            timed_out,
            handle,
        }
    }

    fn finish(mut self) -> bool {
        let (lock, cv) = &*self.done;
        *lock.lock().unwrap_or_else(|e| e.into_inner()) = true;
        cv.notify_one();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        self.timed_out.load(Ordering::Acquire)
    }
}

impl Drop for Watchdog {
    fn drop(&mut self) {
        let (lock, cv) = &*self.done;
        *lock.lock().unwrap_or_else(|e| e.into_inner()) = true;
        cv.notify_one();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

struct ScopedRt(*mut ExactHermesRt);

impl Drop for ScopedRt {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { exact_hermes_destroy(self.0) };
        }
    }
}

fn c_err_string(buf: &[c_char]) -> String {
    unsafe { CStr::from_ptr(buf.as_ptr()) }
        .to_string_lossy()
        .into_owned()
}

/// Thin Hermes v1 stateless JS engine implementing `exact_js_api::JsEngine`.
pub struct HermesEngine {
    config: EngineConfig,
    prelude_hbc: Vec<u8>,
    crypto: SessionCrypto,
    retired: Option<String>,
}

impl HermesEngine {
    pub fn new(config: EngineConfig) -> Result<Self, RuntimeFault> {
        let prelude_hbc = compile_script_to_hbc("exact:v1-prelude.js", V1_PRELUDE_JS)?;
        Ok(Self {
            crypto: SessionCrypto::new(config.agent_seed),
            config,
            prelude_hbc,
            retired: None,
        })
    }

    /// Execute `export` with a borrowed external `ArrayBuffer` that is deterministically
    /// detached before returning, optionally running `post_export` in the same call context
    /// to verify any retained `Uint8Array` view observes `byteLength === 0`.
    pub fn call_with_detached_buffer(
        &mut self,
        module: &CompiledModule,
        export: &str,
        post_export: Option<&str>,
        payload: &[u8],
    ) -> Result<Value, RuntimeFault> {
        self.ensure_ready(module)?;
        let config = self.config.clone();
        let prelude_hbc = &self.prelude_hbc;
        let mut host = CallHostState {
            crypto: &mut self.crypto,
            entropy_draws: 0,
            console_lines: Vec::new(),
        };
        let mut err_buf = [0 as c_char; 512];
        let rt_ptr = unsafe {
            exact_hermes_create(
                config.memory_limit_bytes,
                config.disable_eval,
                true,
                host.callbacks(),
                err_buf.as_mut_ptr(),
                err_buf.len(),
            )
        };
        if rt_ptr.is_null() {
            return Err(RuntimeFault::RuntimeError {
                detail: c_err_string(&err_buf),
            });
        }
        let rt = ScopedRt(rt_ptr);
        let wd = Watchdog::start(rt.0, config.runaway_timeout_ms);
        let res = run_detached_inner(
            &config,
            prelude_hbc,
            rt.0,
            module,
            export,
            post_export,
            payload,
        );
        let timed_out = wd.finish();
        drop(rt);
        drop(host);
        self.finalize_result(res, timed_out)
    }

    /// Exercise carrier-supplied external `ArrayBuffer` allocations against `memory_limit_bytes`
    /// to prove cumulative external-memory containment covers host-imported buffers too.
    pub fn test_carrier_buffer_oom(
        &mut self,
        count: usize,
        chunk_bytes: usize,
    ) -> Result<(), RuntimeFault> {
        if let Some(prior) = &self.retired {
            return Err(RuntimeFault::EngineRetired {
                prior_fault: prior.clone(),
            });
        }
        let config = self.config.clone();
        let mut host = CallHostState {
            crypto: &mut self.crypto,
            entropy_draws: 0,
            console_lines: Vec::new(),
        };
        let mut err_buf = [0 as c_char; 512];
        let rt_ptr = unsafe {
            exact_hermes_create(
                config.memory_limit_bytes,
                config.disable_eval,
                false,
                host.callbacks(),
                err_buf.as_mut_ptr(),
                err_buf.len(),
            )
        };
        if rt_ptr.is_null() {
            return Err(RuntimeFault::RuntimeError {
                detail: c_err_string(&err_buf),
            });
        }
        let rt = ScopedRt(rt_ptr);
        let rc = unsafe {
            exact_hermes_push_carrier_buffers(
                rt.0,
                count,
                chunk_bytes,
                err_buf.as_mut_ptr(),
                err_buf.len(),
            )
        };
        drop(rt);
        drop(host);
        let res = map_status(&config, rc, "", &err_buf).map(|_| ());
        self.finalize_result(res, false)
    }

    fn ensure_ready(&self, module: &CompiledModule) -> Result<(), RuntimeFault> {
        if let Some(prior) = &self.retired {
            return Err(RuntimeFault::EngineRetired {
                prior_fault: prior.clone(),
            });
        }
        if module.format != BytecodeFormat::Hermes {
            return Err(RuntimeFault::InvalidBytecode {
                detail: format!("expected Hermes bytecode, got {:?}", module.format),
            });
        }
        Ok(())
    }

    fn finalize_result<T>(
        &mut self,
        res: Result<T, RuntimeFault>,
        timed_out: bool,
    ) -> Result<T, RuntimeFault> {
        let res = if timed_out {
            Err(RuntimeFault::TurnTimeout {
                timeout_ms: self.config.runaway_timeout_ms,
            })
        } else {
            res
        };
        if let Err(ref fault) = res {
            if fault.retires_vm() {
                self.retired = Some(fault.to_string());
            }
        }
        res
    }
}

fn run_prelude_and_module(
    config: &EngineConfig,
    prelude_hbc: &[u8],
    rt: *mut ExactHermesRt,
    module: &CompiledModule,
) -> Result<(), RuntimeFault> {
    let mut err_buf = [0 as c_char; 512];
    let rc = unsafe {
        exact_hermes_run_prelude(
            rt,
            prelude_hbc.as_ptr(),
            prelude_hbc.len(),
            config.freeze_intrinsics,
            err_buf.as_mut_ptr(),
            err_buf.len(),
        )
    };
    map_status(config, rc, "prelude", &err_buf)?;

    let url = CString::new(module.name.as_str()).unwrap_or_else(|_| CString::new("mod").unwrap());
    let rc = unsafe {
        exact_hermes_eval_hbc(
            rt,
            module.bytes.as_ptr(),
            module.bytes.len(),
            url.as_ptr(),
            err_buf.as_mut_ptr(),
            err_buf.len(),
        )
    };
    map_status(config, rc, &module.name, &err_buf)
}

fn run_detached_inner(
    config: &EngineConfig,
    prelude_hbc: &[u8],
    rt: *mut ExactHermesRt,
    module: &CompiledModule,
    export: &str,
    post_export: Option<&str>,
    payload: &[u8],
) -> Result<Value, RuntimeFault> {
    run_prelude_and_module(config, prelude_hbc, rt, module)?;
    let mut out = ExactBytesOut::default();
    let mut err_buf = [0 as c_char; 512];
    let (post_ptr, post_len) = match post_export {
        Some(p) => (p.as_ptr(), p.len()),
        None => (std::ptr::null(), 0),
    };
    let rc = unsafe {
        exact_hermes_call_with_detached_buffer(
            rt,
            export.as_ptr(),
            export.len(),
            post_ptr,
            post_len,
            payload.as_ptr(),
            payload.len(),
            &mut out,
            err_buf.as_mut_ptr(),
            err_buf.len(),
        )
    };
    map_status(config, rc, export, &err_buf)?;
    decode_value(out.as_slice(), None).map_err(|detail| RuntimeFault::RuntimeError { detail })
}

fn map_status(
    config: &EngineConfig,
    rc: i32,
    export: &str,
    err_buf: &[c_char],
) -> Result<(), RuntimeFault> {
    match rc {
        EXACT_HERMES_OK => Ok(()),
        EXACT_HERMES_OOM => Err(RuntimeFault::MemoryLimitExceeded {
            limit_bytes: config.memory_limit_bytes,
        }),
        EXACT_HERMES_TIMEOUT => Err(RuntimeFault::TurnTimeout {
            timeout_ms: config.runaway_timeout_ms,
        }),
        EXACT_HERMES_UNSETTLED_PROMISE => Err(RuntimeFault::UnsettledMicrotask {
            detail: c_err_string(err_buf),
        }),
        EXACT_HERMES_UNKNOWN_EXPORT => Err(RuntimeFault::UnknownExport {
            name: {
                let s = c_err_string(err_buf);
                if s.is_empty() {
                    export.to_string()
                } else {
                    s
                }
            },
        }),
        EXACT_HERMES_JS_ERROR => Err(RuntimeFault::RuntimeError {
            detail: c_err_string(err_buf),
        }),
        _ => Err(RuntimeFault::RuntimeError {
            detail: c_err_string(err_buf),
        }),
    }
}

impl JsEngine for HermesEngine {
    fn format(&self) -> BytecodeFormat {
        BytecodeFormat::Hermes
    }

    fn config(&self) -> &EngineConfig {
        &self.config
    }

    fn compile_module(
        &self,
        module_name: &str,
        source: &str,
    ) -> Result<CompiledModule, RuntimeFault> {
        check_forbidden_globals(source)?;
        let wrapped = wrap_module_for_hermes(source);
        let bytes = compile_script_to_hbc(module_name, &wrapped)?;
        Ok(CompiledModule {
            name: module_name.to_string(),
            format: BytecodeFormat::Hermes,
            bytes,
        })
    }

    fn call_stateless(
        &mut self,
        module: &CompiledModule,
        export: &str,
        args: &[Value],
        signature: Option<&CallSignature>,
    ) -> Result<CallOutcome, RuntimeFault> {
        self.ensure_ready(module)?;
        let arg_shapes = signature.map(|s| s.args.as_slice());
        let args_wire = encode_args(args, arg_shapes)
            .map_err(|detail| RuntimeFault::BadArguments { detail })?;

        let config = self.config.clone();
        let prelude_hbc = &self.prelude_hbc;
        let mut host = CallHostState {
            crypto: &mut self.crypto,
            entropy_draws: 0,
            console_lines: Vec::new(),
        };
        let mut err_buf = [0 as c_char; 512];
        let rt_ptr = unsafe {
            exact_hermes_create(
                config.memory_limit_bytes,
                config.disable_eval,
                false,
                host.callbacks(),
                err_buf.as_mut_ptr(),
                err_buf.len(),
            )
        };
        if rt_ptr.is_null() {
            return Err(RuntimeFault::RuntimeError {
                detail: c_err_string(&err_buf),
            });
        }
        let rt = ScopedRt(rt_ptr);
        let wd = Watchdog::start(rt.0, config.runaway_timeout_ms);

        let call_res = (|| -> Result<Vec<u8>, RuntimeFault> {
            run_prelude_and_module(&config, prelude_hbc, rt.0, module)?;
            let mut out = ExactBytesOut::default();
            let mut err_buf = [0 as c_char; 512];
            let rc = unsafe {
                exact_hermes_call_export(
                    rt.0,
                    export.as_ptr(),
                    export.len(),
                    args_wire.as_ptr(),
                    args_wire.len(),
                    &mut out,
                    err_buf.as_mut_ptr(),
                    err_buf.len(),
                )
            };
            map_status(&config, rc, export, &err_buf)?;
            let ret_shape = signature.and_then(|s| s.result.as_ref());
            let val = decode_value(out.as_slice(), ret_shape)
                .map_err(|detail| RuntimeFault::RuntimeError { detail })?;
            Ok(val.to_bytes())
        })();

        let timed_out = wd.finish();
        drop(rt);
        let entropy_draws = host.entropy_draws;
        let console_lines = host.console_lines;
        let value_bytes = self.finalize_result(call_res, timed_out)?;
        Ok(CallOutcome {
            value_bytes,
            entropy_draws,
            console_lines,
            engine_crossings: 1,
        })
    }

    fn is_retired(&self) -> bool {
        self.retired.is_some()
    }

    fn live_vm_count(&self) -> usize {
        // v1 stateless Thin Hermes creates and destroys its isolated HermesRuntime per call,
        // retaining 0 idle or dead VM instances between calls (W10: 0 retained dead VMs).
        0
    }
}
