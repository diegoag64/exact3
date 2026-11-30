//! Seeded W1 containment, stateless isolation, prelude, and W10 cost-law tests for
//! `exact-js-runtime` (LLP 1198 D3, D5, Step 3).

use exact_engine_api::{Call, CallFailure, CallFailureKind, Reply};
use exact_js_api::{CallSignature, EngineConfig, JsEngine, RuntimeFault, StatelessDispatcher};
use exact_js_runtime::{check_forbidden_globals, QjsEngine};
use exact_js_value::Shape;
use exact_plan::Value;
use std::collections::BTreeMap;

fn test_config() -> EngineConfig {
    EngineConfig {
        memory_limit_bytes: 16 * 1024 * 1024,
        runaway_timeout_ms: 2_000,
        ..EngineConfig::default()
    }
}

fn call_value(
    engine: &mut QjsEngine,
    module: &exact_js_api::CompiledModule,
    export: &str,
    args: &[Value],
) -> Value {
    let outcome = engine.call_stateless(module, export, args, None).unwrap();
    assert_eq!(
        outcome.engine_crossings, 1,
        "W10: 1 engine crossing per call"
    );
    Value::from_bytes(&outcome.value_bytes).unwrap()
}

/// W1: all three cross-call state leakage patterns (`let`, mutated `const` object/Map,
/// and IIFE closure state) must return `1` on every call — never `2`.
#[test]
fn seeded_cross_call_module_state_is_isolated() {
    let mut engine = QjsEngine::new(test_config()).unwrap();
    let module = engine
        .compile_module(
            "stateful_seed.ts",
            r#"
            let letCount = 0;
            export const incLet = () => ++letCount;

            const stateObj = { n: 0 };
            export const incConstObj = () => ++stateObj.n;

            const cache = new Map();
            export const incConstMap = () => {
                const next = (cache.get("k") || 0) + 1;
                cache.set("k", next);
                return next;
            };

            export const incClosure = (() => {
                let captured = 0;
                return () => ++captured;
            })();
            "#,
        )
        .unwrap();

    for export in ["incLet", "incConstObj", "incConstMap", "incClosure"] {
        assert_eq!(
            call_value(&mut engine, &module, export, &[]),
            Value::Number(1.0),
            "{export} call 1"
        );
        assert_eq!(
            call_value(&mut engine, &module, export, &[]),
            Value::Number(1.0),
            "{export} call 2 must not leak state"
        );
    }
}

/// W1 (zod 4 / effect compatibility): `globalThis` stays extensible within one call
/// so libraries can initialize per-realm registries, while writes vanish after the call.
#[test]
fn seeded_global_this_is_extensible_within_call_and_discarded_across_calls() {
    let mut engine = QjsEngine::new(test_config()).unwrap();
    let module = engine
        .compile_module(
            "zod_registry.ts",
            r#"
            globalThis.__zod_globalRegistry = globalThis.__zod_globalRegistry ?? { count: 0 };
            globalThis.__zod_globalRegistry.count += 1;
            export const count = () => globalThis.__zod_globalRegistry.count;
            "#,
        )
        .unwrap();

    assert_eq!(
        call_value(&mut engine, &module, "count", &[]),
        Value::Number(1.0)
    );
    assert_eq!(
        call_value(&mut engine, &module, "count", &[]),
        Value::Number(1.0)
    );
}

/// W1 (override-mistake safety + E17 frozen prototypes): strict-mode `Error` subclass
/// assigning `this.name = "E"` succeeds under frozen prototypes, while mutating shared
/// prototypes directly throws and never leaks.
#[test]
fn seeded_frozen_prototypes_allow_error_subclass_and_refuse_prototype_mutation() {
    let mut engine = QjsEngine::new(test_config()).unwrap();
    let module = engine
        .compile_module(
            "prototypes.ts",
            r#"
            class CustomError extends Error {
                constructor(msg) {
                    super(msg);
                    this.name = "CustomError";
                }
            }
            export const subclassOk = () => {
                const e = new CustomError("boom");
                return `${e.name}:${e.message}`;
            };
            export const mutateObjectProto = () => {
                Object.prototype.polluted = 123;
                return Object.prototype.polluted;
            };
            export const mutateErrorProtoName = () => {
                Error.prototype.name = "Tampered";
                return Error.prototype.name;
            };
            export const readPolluted = () => typeof ({}).polluted;
            "#,
        )
        .unwrap();

    assert_eq!(
        call_value(&mut engine, &module, "subclassOk", &[]),
        Value::str("CustomError:boom")
    );
    assert!(matches!(
        engine.call_stateless(&module, "mutateObjectProto", &[], None),
        Err(RuntimeFault::RuntimeError { .. })
    ));
    assert!(matches!(
        engine.call_stateless(&module, "mutateErrorProtoName", &[], None),
        Err(RuntimeFault::RuntimeError { .. })
    ));
    assert_eq!(
        call_value(&mut engine, &module, "readPolluted", &[]),
        Value::str("undefined")
    );
}

/// W1: microtasks scheduled via `queueMicrotask` / resolved promises drain within the turn,
/// while an unsettled Promise returned by the export fails with `UnsettledMicrotask`.
#[test]
fn seeded_microtasks_drain_and_unsettled_promise_is_refused() {
    let mut engine = QjsEngine::new(test_config()).unwrap();
    let module = engine
        .compile_module(
            "async_cases.ts",
            r#"
            export const resolved = () => new Promise((resolve) => {
                let x = 1;
                queueMicrotask(() => {
                    x += 41;
                    resolve(x);
                });
            });
            export const unsettled = () => new Promise(() => {});
            export const rejected = () => Promise.reject(new Error("rejected-boom"));
            "#,
        )
        .unwrap();

    assert_eq!(
        call_value(&mut engine, &module, "resolved", &[]),
        Value::Number(42.0)
    );
    assert!(matches!(
        engine.call_stateless(&module, "unsettled", &[], None),
        Err(RuntimeFault::UnsettledMicrotask { .. })
    ));
    assert!(matches!(
        engine.call_stateless(&module, "rejected", &[], None),
        Err(RuntimeFault::RuntimeError { ref detail }) if detail.contains("rejected-boom")
    ));
}

/// W1: JS object allocation exceeding 16 MiB hits `MemoryLimitExceeded`, retires the VM
/// (`live_vm_count() == 0`), refuses reuse, and lets a fresh VM run cleanly.
#[test]
fn seeded_oom_js_objects_16mib_retires_vm_and_host_survives() {
    let cfg = test_config();
    let mut engine = QjsEngine::new(cfg.clone()).unwrap();
    let module = engine
        .compile_module(
            "oom_objects.ts",
            r#"
            export const blowup = () => {
                const a = [];
                for (let i = 0; i < 2000000; i++) a.push({ i, s: "payload-0123456789abcdef" });
                return a.length;
            };
            export const healthy = () => "alive";
            "#,
        )
        .unwrap();

    let err = engine
        .call_stateless(&module, "blowup", &[], None)
        .unwrap_err();
    assert!(
        matches!(err, RuntimeFault::MemoryLimitExceeded { limit_bytes } if limit_bytes == 16 * 1024 * 1024),
        "expected MemoryLimitExceeded, got {err:?}"
    );
    assert!(engine.is_retired());
    assert_eq!(engine.live_vm_count(), 0, "W10: 0 retained dead VMs");
    assert!(matches!(
        engine.call_stateless(&module, "healthy", &[], None),
        Err(RuntimeFault::EngineRetired { .. })
    ));

    let mut replacement = QjsEngine::new(cfg).unwrap();
    assert_eq!(
        call_value(&mut replacement, &module, "healthy", &[]),
        Value::str("alive")
    );
}

/// W1: `Uint8Array` / `ArrayBuffer` allocation past 16 MiB is caught by the native allocator
/// (never bypassed like unpatched external buffers) and retires the VM cleanly.
#[test]
fn seeded_oom_uint8array_16mib_is_contained_by_native_allocator() {
    let mut engine = QjsEngine::new(test_config()).unwrap();
    let module = engine
        .compile_module(
            "oom_buffers.ts",
            r#"
            export const blowupBuffers = () => {
                const chunks = [];
                for (let i = 0; i < 64; i++) {
                    const b = new Uint8Array(1024 * 1024);
                    b[0] = i;
                    chunks.push(b);
                }
                return chunks.length;
            };
            "#,
        )
        .unwrap();

    let err = engine
        .call_stateless(&module, "blowupBuffers", &[], None)
        .unwrap_err();
    assert!(
        matches!(err, RuntimeFault::MemoryLimitExceeded { .. }),
        "expected MemoryLimitExceeded on Uint8Array OOM, got {err:?}"
    );
    assert!(engine.is_retired());
    assert_eq!(engine.live_vm_count(), 0);
}

/// W1: spoofed `throw null` and `throw new Error("out of memory")` must NEVER be
/// misclassified as `MemoryLimitExceeded` and must NOT retire the VM.
#[test]
fn seeded_spoofed_oom_exceptions_are_not_misclassified_as_oom() {
    let mut engine = QjsEngine::new(test_config()).unwrap();
    let module = engine
        .compile_module(
            "spoof_oom.ts",
            r#"
            export const throwNull = () => { throw null; };
            export const throwOomText = () => { throw new Error("out of memory"); };
            export const ok = () => 7;
            "#,
        )
        .unwrap();

    let e1 = engine
        .call_stateless(&module, "throwNull", &[], None)
        .unwrap_err();
    assert!(
        matches!(e1, RuntimeFault::RuntimeError { .. }),
        "throw null must be RuntimeError, got {e1:?}"
    );
    assert!(!engine.is_retired());

    let e2 = engine
        .call_stateless(&module, "throwOomText", &[], None)
        .unwrap_err();
    assert!(
        matches!(e2, RuntimeFault::RuntimeError { .. }),
        "spoofed OOM string must be RuntimeError, got {e2:?}"
    );
    assert!(!engine.is_retired());

    assert_eq!(
        call_value(&mut engine, &module, "ok", &[]),
        Value::Number(7.0)
    );
}

/// W1: `while (true)` infinite loop is stopped by the 20 ms watchdog interrupt and retires the VM.
#[test]
fn seeded_runaway_infinite_loop_stops_at_watchdog_backstop() {
    let cfg = EngineConfig {
        runaway_timeout_ms: 20,
        ..test_config()
    };
    let mut engine = QjsEngine::new(cfg).unwrap();
    let module = engine
        .compile_module("spin.ts", "export const spin = () => { while (true) {} };")
        .unwrap();

    let started = std::time::Instant::now();
    let err = engine
        .call_stateless(&module, "spin", &[], None)
        .unwrap_err();
    let elapsed = started.elapsed();
    assert!(
        matches!(err, RuntimeFault::TurnTimeout { timeout_ms: 20 }),
        "expected TurnTimeout(20), got {err:?}"
    );
    assert!(
        elapsed < std::time::Duration::from_secs(2),
        "watchdog took {elapsed:?}"
    );
    assert!(engine.is_retired());
    assert_eq!(engine.live_vm_count(), 0);
}

/// W1: release builds refuse both `eval("1+1")` and `new Function("return 1")()`.
#[test]
fn seeded_release_hardening_refuses_eval_and_function_constructor() {
    let mut engine = QjsEngine::new(test_config()).unwrap();
    let module = engine
        .compile_module(
            "dynamic_code.ts",
            r#"
            export const tryEval = () => eval("1+1");
            export const tryFunction = () => new Function("return 1+1")();
            "#,
        )
        .unwrap();

    assert!(
        matches!(
            engine.call_stateless(&module, "tryEval", &[], None),
            Err(RuntimeFault::ForbiddenGlobal { .. } | RuntimeFault::RuntimeError { .. })
        ),
        "eval must fail in release mode"
    );
    assert!(
        matches!(
            engine.call_stateless(&module, "tryFunction", &[], None),
            Err(RuntimeFault::ForbiddenGlobal { .. } | RuntimeFault::RuntimeError { .. })
        ),
        "Function constructor must fail in release mode"
    );
}

/// W1: unguarded forbidden browser globals fail static admission, while guarded feature checks pass.
#[test]
fn seeded_forbidden_global_admission_allows_guarded_and_refuses_unguarded() {
    assert!(check_forbidden_globals(
        r#"export const isBrowser = () => typeof window !== "undefined" && typeof document !== "undefined";"#
    )
    .is_ok());
    assert!(matches!(
        check_forbidden_globals("export const bad = () => window.location.href;"),
        Err(RuntimeFault::ForbiddenGlobal { ref name }) if name == "window"
    ));
    assert!(matches!(
        check_forbidden_globals("export const bad = () => navigator.userAgent;"),
        Err(RuntimeFault::ForbiddenGlobal { ref name }) if name == "navigator"
    ));
}

/// W1: a borrowed pass-through buffer is readable synchronously during the callback and
/// deterministically detached before return (retained view reads `byteLength === 0`).
#[test]
fn seeded_detached_passthrough_buffer_cannot_be_read_after_return() {
    let mut engine = QjsEngine::new(test_config()).unwrap();
    let module = engine
        .compile_module(
            "passthrough.ts",
            r#"
            let retained = null;
            export const inspect = (ab) => {
                const view = new Uint8Array(ab);
                retained = view;
                return view.byteLength === 4 && view[0] === 10 && view[3] === 40;
            };
            export const readRetainedLength = () => retained ? retained.byteLength : -1;
            "#,
        )
        .unwrap();

    let payload = [10u8, 20, 30, 40];
    let during = engine
        .call_with_detached_buffer(&module, "inspect", None, &payload)
        .unwrap();
    assert_eq!(during, Value::Bool(true));

    let after_len = engine
        .call_with_detached_buffer(&module, "inspect", Some("readRetainedLength"), &payload)
        .unwrap();
    assert_eq!(
        after_len,
        Value::Number(0.0),
        "retained ArrayBuffer view must be detached (byteLength == 0) after return"
    );
}

/// W1: two sessions own independent `AgentStream` instances (`"typescript"` label), never
/// sharing randomness state across sessions, and mark `entropy_draws` per call (E20 / E1).
#[test]
fn seeded_two_sessions_have_isolated_crypto_streams_and_mark_entropy() {
    let cfg_a = EngineConfig {
        agent_seed: Some(1),
        ..test_config()
    };
    let cfg_b = EngineConfig {
        agent_seed: Some(1),
        ..test_config()
    };
    let mut session_a = QjsEngine::new(cfg_a).unwrap();
    let mut session_b = QjsEngine::new(cfg_b).unwrap();
    let module = session_a
        .compile_module(
            "crypto_mod.ts",
            r#"
            export const nextUuid = () => crypto.randomUUID();
            export const sha256Hex = async (text) => {
                const bytes = new TextEncoder().encode(text);
                const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", bytes));
                return Array.from(digest).map((b) => b.toString(16).padStart(2, "0")).join("");
            };
            "#,
        )
        .unwrap();

    // Pinned first UUID of the `"typescript"` seed-1 ChaCha20 stream (`data/src/crypto.rs:292`).
    let a1 = session_a
        .call_stateless(&module, "nextUuid", &[], None)
        .unwrap();
    let a2 = session_a
        .call_stateless(&module, "nextUuid", &[], None)
        .unwrap();
    let b1 = session_b
        .call_stateless(&module, "nextUuid", &[], None)
        .unwrap();
    assert_eq!(a1.entropy_draws, 1);
    assert_eq!(b1.entropy_draws, 1);
    assert_eq!(
        Value::from_bytes(&a1.value_bytes).unwrap(),
        Value::str("deb201fb-035c-4c32-bbbf-3da08991a485")
    );
    // Session B starts at the beginning of its own stream, unaffected by Session A's draws!
    assert_eq!(a1.value_bytes, b1.value_bytes);
    assert_ne!(a1.value_bytes, a2.value_bytes);

    // Pure SHA-256 digest draws 0 entropy and matches standard vector for "abc".
    let hash = session_a
        .call_stateless(&module, "sha256Hex", &[Value::str("abc")], None)
        .unwrap();
    assert_eq!(hash.entropy_draws, 0);
    assert_eq!(
        Value::from_bytes(&hash.value_bytes).unwrap(),
        Value::str("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
    );
}

/// End-to-end v1 seam test: `StatelessDispatcher` binds directly to `exact_engine_api::Call`
/// and `Reply::Called`, encodes/decodes typed records via direct binary wire, survives a
/// containment fault by spawning a fresh VM, and exercises the v1 stateless prelude.
#[test]
fn seeded_engine_api_call_and_reply_roundtrip_with_fault_recovery() {
    let cfg = EngineConfig {
        runaway_timeout_ms: 25,
        ..test_config()
    };
    let compiler = QjsEngine::new(cfg.clone()).unwrap();
    let module = compiler
        .compile_module(
            "app.ts",
            r#"
            export const greet = (input) => {
                const u = new URL("/items?tag=exact", "https://example.test");
                const cloned = structuredClone({ who: input.name, tag: u.searchParams.get("tag") });
                const dec = new TextDecoder().decode(new TextEncoder().encode(cloned.who));
                console.log("greeted", dec);
                return { greeting: `hi ${dec} (${cloned.tag})`, ok: true };
            };
            export const hang = () => { while (true) {} };
            "#,
        )
        .unwrap();

    let mut sigs = BTreeMap::new();
    sigs.insert(
        "greet".into(),
        CallSignature {
            args: vec![Shape::Record(vec![("name".into(), Shape::String)])],
            result: Some(Shape::Record(vec![
                ("greeting".into(), Shape::String),
                ("ok".into(), Shape::Bool),
            ])),
        },
    );

    let mut dispatcher =
        StatelessDispatcher::new(cfg, |c| QjsEngine::new(c.clone()), module, sigs).unwrap();

    let greet_call = Call {
        capability: 1u64,
        target: "welcome".into(),
        source: "greet".into(),
        args: Value::list(vec![Value::record(vec![Value::str("world")])]).to_bytes(),
    };
    let reply = dispatcher.answer(&greet_call);
    let expected =
        Value::record(vec![Value::str("hi world (exact)"), Value::Bool(true)]).to_bytes();
    assert_eq!(reply, Reply::Called(Ok(expected.clone())));
    assert_eq!(
        dispatcher.records()[0].console_lines,
        vec!["[log] greeted world"]
    );

    // Runaway call fails cleanly via CallFailureKind::Unavailable and drops the dead VM.
    let hang_call = Call {
        capability: 2u64,
        target: "bad".into(),
        source: "hang".into(),
        args: Value::list(vec![]).to_bytes(),
    };
    assert!(matches!(
        dispatcher.answer(&hang_call),
        Reply::Called(Err(CallFailure {
            kind: CallFailureKind::Unavailable,
            ref message,
        })) if message.starts_with("[js:timeout] hang:")
    ));
    assert_eq!(dispatcher.live_vm_count(), 0);

    // Subsequent call automatically spins up a fresh VM and succeeds identically.
    assert_eq!(dispatcher.answer(&greet_call), Reply::Called(Ok(expected)));
    assert_eq!(dispatcher.replacements(), 1);
    assert_eq!(dispatcher.live_vm_count(), 1);
}
