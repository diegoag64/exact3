//! Seeded W1 containment, stateless isolation, ES2023+ parity, and W10 cost-law tests for
//! Thin Hermes (`exact-js-hermes`; LLP 1198 D3, D5, Step 3b).

use exact_engine_api::{Call, CallFailure, CallFailureKind, Reply};
use exact_js_api::{CallSignature, EngineConfig, JsEngine, RuntimeFault, StatelessDispatcher};
use exact_js_hermes::{check_forbidden_globals, BundleInput, HermesEngine};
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

fn compile_fixture(
    engine: &HermesEngine,
    name: &str,
    body: &str,
    exports: &[&str],
) -> Result<exact_js_api::CompiledModule, RuntimeFault> {
    let source = format!("{body}\nexport {{ {} }};", exports.join(", "));
    let range = body.len() + 1..source.len();
    let bindings: Vec<_> = exports
        .iter()
        .map(|name| (name.to_string(), name.to_string()))
        .collect();
    engine.compile_bundle(
        name,
        &BundleInput::admit(&source, range.clone(), &bindings)?,
        Some(range),
    )
}

fn call_value(
    engine: &mut HermesEngine,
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

#[test]
fn seeded_cross_call_module_state_is_isolated() {
    let mut engine = HermesEngine::new(test_config()).unwrap();
    let module = compile_fixture(
        &engine,
        "stateful_seed.ts",
        r#"
            let letCount = 0;
            const incLet = () => ++letCount;

            const stateObj = { n: 0 };
            const incConstObj = () => ++stateObj.n;

            const cache = new Map();
            const incConstMap = () => {
                const next = (cache.get("k") || 0) + 1;
                cache.set("k", next);
                return next;
            };

            const incClosure = (() => {
                let captured = 0;
                return () => ++captured;
            })();
            "#,
        &["incLet", "incConstObj", "incConstMap", "incClosure"],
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

#[test]
fn seeded_global_this_is_extensible_within_call_and_discarded_across_calls() {
    let mut engine = HermesEngine::new(test_config()).unwrap();
    let module = compile_fixture(
        &engine,
        "zod_registry.ts",
        r#"
            globalThis.__zod_globalRegistry = globalThis.__zod_globalRegistry ?? { count: 0 };
            globalThis.__zod_globalRegistry.count += 1;
            const count = () => globalThis.__zod_globalRegistry.count;
            "#,
        &["count"],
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

#[test]
fn seeded_frozen_prototypes_allow_error_subclass_and_refuse_prototype_mutation() {
    let mut engine = HermesEngine::new(test_config()).unwrap();
    let module = compile_fixture(
        &engine,
        "prototypes.ts",
        r#"
            class CustomError extends Error {
                constructor(msg) {
                    super(msg);
                    this.name = "CustomError";
                }
            }
            const subclassOk = () => {
                const e = new CustomError("boom");
                return `${e.name}:${e.message}`;
            };
            const mutateObjectProto = () => {
                Object.prototype.polluted = 123;
                return Object.prototype.polluted;
            };
            const mutateErrorProtoName = () => {
                Error.prototype.name = "Tampered";
                return Error.prototype.name;
            };
            const readPolluted = () => typeof ({}).polluted;
            "#,
        &[
            "subclassOk",
            "mutateObjectProto",
            "mutateErrorProtoName",
            "readPolluted",
        ],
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

#[test]
fn seeded_microtasks_drain_and_unsettled_promise_is_refused() {
    let mut engine = HermesEngine::new(test_config()).unwrap();
    let module = compile_fixture(
        &engine,
        "async_cases.ts",
        r#"
            const resolved = () => new Promise((resolve) => {
                let x = 1;
                queueMicrotask(() => {
                    x += 41;
                    resolve(x);
                });
            });
            const unsettled = () => new Promise(() => {});
            const rejected = () => Promise.reject(new Error("rejected-boom"));
            "#,
        &["resolved", "unsettled", "rejected"],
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

#[test]
fn seeded_oom_js_objects_16mib_retires_vm_and_host_survives() {
    let cfg = test_config();
    let mut engine = HermesEngine::new(cfg.clone()).unwrap();
    let module = compile_fixture(
        &engine,
        "oom_objects.ts",
        r#"
            const blowup = () => {
                const a = [];
                for (let i = 0; i < 2000000; i++) a.push({ i, s: "payload-0123456789abcdef" });
                return a.length;
            };
            const healthy = () => "alive";
            "#,
        &["blowup", "healthy"],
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
    assert_eq!(engine.live_vm_count(), 0);
    assert!(matches!(
        engine.call_stateless(&module, "healthy", &[], None),
        Err(RuntimeFault::EngineRetired { .. })
    ));

    let mut replacement = HermesEngine::new(cfg).unwrap();
    assert_eq!(
        call_value(&mut replacement, &module, "healthy", &[]),
        Value::str("alive")
    );
}

#[test]
fn seeded_oom_uint8array_16mib_is_contained_by_native_allocator() {
    let mut engine = HermesEngine::new(test_config()).unwrap();
    let module = compile_fixture(
        &engine,
        "oom_buffers.ts",
        r#"
            const blowupBuffers = () => {
                try {
                    const chunks = [];
                    for (let i = 0; i < 64; i++) {
                        const b = new Uint8Array(1024 * 1024);
                        b[0] = i;
                        chunks.push(b);
                    }
                    return chunks.length;
                } catch (_) {
                    return -1;
                }
            };
            "#,
        &["blowupBuffers"],
    )
    .unwrap();

    let err = engine
        .call_stateless(&module, "blowupBuffers", &[], None)
        .unwrap_err();
    assert!(
        matches!(err, RuntimeFault::MemoryLimitExceeded { .. }),
        "expected unforgeable MemoryLimitExceeded on Uint8Array OOM, got {err:?}"
    );
    assert!(engine.is_retired());
    assert_eq!(engine.live_vm_count(), 0);
}

#[test]
fn seeded_carrier_supplied_external_arraybuffers_respect_16mib_cap() {
    let mut engine = HermesEngine::new(test_config()).unwrap();
    let err = engine.test_carrier_buffer_oom(32, 1024 * 1024).unwrap_err();
    assert!(
        matches!(err, RuntimeFault::MemoryLimitExceeded { limit_bytes } if limit_bytes == 16 * 1024 * 1024),
        "expected carrier-supplied external ArrayBuffers to hit 16 MiB cap, got {err:?}"
    );
    assert!(engine.is_retired());
}

#[test]
fn seeded_spoofed_oom_exceptions_are_not_misclassified_as_oom() {
    let mut engine = HermesEngine::new(test_config()).unwrap();
    let module = compile_fixture(
        &engine,
        "spoof_oom.ts",
        r#"
            const throwNull = () => { throw null; };
            const throwOomText = () => { throw new Error("out of memory"); };
            const ok = () => 7;
            "#,
        &["throwNull", "throwOomText", "ok"],
    )
    .unwrap();

    let e1 = engine
        .call_stateless(&module, "throwNull", &[], None)
        .unwrap_err();
    assert!(
        matches!(e1, RuntimeFault::RuntimeError { .. }),
        "got {e1:?}"
    );
    assert!(!engine.is_retired());

    let e2 = engine
        .call_stateless(&module, "throwOomText", &[], None)
        .unwrap_err();
    assert!(
        matches!(e2, RuntimeFault::RuntimeError { .. }),
        "got {e2:?}"
    );
    assert!(!engine.is_retired());

    assert_eq!(
        call_value(&mut engine, &module, "ok", &[]),
        Value::Number(7.0)
    );
}

#[test]
fn seeded_runaway_infinite_loop_stops_at_watchdog_backstop() {
    let cfg = EngineConfig {
        runaway_timeout_ms: 20,
        ..test_config()
    };
    let mut engine = HermesEngine::new(cfg).unwrap();
    let module = compile_fixture(
        &engine,
        "spin.ts",
        "const spin = () => { while (true) {} };",
        &["spin"],
    )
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

#[test]
fn seeded_release_hardening_refuses_eval_and_function_constructor() {
    let mut engine = HermesEngine::new(test_config()).unwrap();
    let module = compile_fixture(
        &engine,
        "dynamic_code.ts",
        r#"
            const tryEval = () => eval("1+1");
            const tryFunction = () => new Function("return 1+1")();
            "#,
        &["tryEval", "tryFunction"],
    )
    .unwrap();

    assert!(matches!(
        engine.call_stateless(&module, "tryEval", &[], None),
        Err(RuntimeFault::ForbiddenGlobal { .. } | RuntimeFault::RuntimeError { .. })
    ));
    assert!(matches!(
        engine.call_stateless(&module, "tryFunction", &[], None),
        Err(RuntimeFault::ForbiddenGlobal { .. } | RuntimeFault::RuntimeError { .. })
    ));
}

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
}

#[test]
fn seeded_detached_passthrough_buffer_cannot_be_read_after_return() {
    let mut engine = HermesEngine::new(test_config()).unwrap();
    let module = compile_fixture(
        &engine,
        "passthrough.ts",
        r#"
            let retained = null;
            const inspect = (ab) => {
                const view = new Uint8Array(ab);
                retained = view;
                return view.byteLength === 4 && view[0] === 10 && view[3] === 40;
            };
            const readRetainedLength = () => retained ? retained.byteLength : -1;
            "#,
        &["inspect", "readRetainedLength"],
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

#[test]
fn seeded_es2023_block_scoping_tosorted_and_hermes_internal_hidden() {
    let mut engine = HermesEngine::new(test_config()).unwrap();
    let module = compile_fixture(&engine, "es2023.ts", r#"
            const check = () => {
                const fns = [];
                for (const x of [1, 2, 3]) fns.push(() => x);
                const loopRes = fns.map((f) => f()).join(",");
                const orig = [3, 1, 2];
                const sorted = orig.toSorted((a, b) => a - b);
                const ta = new Uint8Array([9, 2, 5]);
                const taSorted = ta.toSorted();
                const hiHidden = typeof globalThis.gc === "undefined"
                    && Object.keys(globalThis.HermesInternal || {}).length === 0;
                return `${loopRes}|${orig.join("")}|${sorted.join("")}|${ta[0]}${taSorted[0]}|${hiHidden}`;
            };
            "#, &["check"])
        .unwrap();

    assert_eq!(
        call_value(&mut engine, &module, "check", &[]),
        Value::str("1,2,3|312|123|92|true")
    );
}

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
    let mut session_a = HermesEngine::new(cfg_a).unwrap();
    let mut session_b = HermesEngine::new(cfg_b).unwrap();
    let module = compile_fixture(
        &session_a,
        "crypto_mod.ts",
        r#"
            const nextUuid = () => crypto.randomUUID();
            const sha256Hex = async (text) => {
                const bytes = new TextEncoder().encode(text);
                const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", bytes));
                return Array.from(digest).map((b) => b.toString(16).padStart(2, "0")).join("");
            };
            "#,
        &["nextUuid", "sha256Hex"],
    )
    .unwrap();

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
    assert_eq!(a1.value_bytes, b1.value_bytes);
    assert_ne!(a1.value_bytes, a2.value_bytes);

    let hash = session_a
        .call_stateless(&module, "sha256Hex", &[Value::str("abc")], None)
        .unwrap();
    assert_eq!(hash.entropy_draws, 0);
    assert_eq!(
        Value::from_bytes(&hash.value_bytes).unwrap(),
        Value::str("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
    );
}

#[test]
fn console_flood_is_truncated_in_the_call_record_and_resets() {
    let cfg = test_config();
    let compiler = HermesEngine::new(cfg.clone()).unwrap();
    let module = compile_fixture(
        &compiler,
        "console.ts",
        r#"
            const logMany = (n) => {
                const text = "é".repeat(511);
                if (!n) console.log(text.repeat(128));
                for (let i = 0; i < n; i++) console.log(text);
                return n;
            };
            "#,
        &["logMany"],
    )
    .unwrap();
    let mut dispatcher = StatelessDispatcher::new(
        cfg,
        |c| HermesEngine::new(c.clone()),
        module,
        BTreeMap::new(),
    )
    .unwrap();
    let runs = [2, 128, 1024, 0, 2];
    for (capability, n) in runs.into_iter().enumerate() {
        let value = Value::Number(f64::from(n));
        let call = Call {
            capability,
            target: "count".into(),
            source: "logMany".into(),
            args: Value::list(vec![value.clone()]).to_bytes(),
        };
        let started = std::time::Instant::now();
        assert_eq!(
            dispatcher.answer(&call),
            Reply::Called(Ok(value.to_bytes()))
        );
        let lines = &dispatcher.records()[capability].console_lines;
        println!(
            "console case {n}: {} retained bytes in {:?}",
            lines.iter().map(String::len).sum::<usize>(),
            started.elapsed()
        );
    }
    let line = format!("[log] {}", "é".repeat(511));
    let records = dispatcher.records();
    assert_eq!(records.len(), runs.len());
    for record in [&records[0], &records[4]] {
        assert_eq!(record.console_lines, [line.clone(), line.clone()]);
    }
    let marker = "[console truncated]";
    assert_eq!(records[3].console_lines, [marker]);
    let retained = (64 * 1024 - marker.len()) / line.len();
    let mut expected = vec![line; retained];
    expected.push(marker.into());
    for record in &records[1..3] {
        assert_eq!(
            record.console_lines.iter().map(String::len).sum::<usize>(),
            expected.iter().map(String::len).sum::<usize>(),
            "console byte limit"
        );
        assert_eq!(record.console_lines, expected);
    }
}

#[test]
fn seeded_engine_api_call_and_reply_roundtrip_with_fault_recovery() {
    let cfg = EngineConfig {
        runaway_timeout_ms: 25,
        ..test_config()
    };
    let compiler = HermesEngine::new(cfg.clone()).unwrap();
    let module = compile_fixture(
        &compiler,
        "app.ts",
        r#"
            const greet = (input) => {
                const u = new URL("/items?tag=exact", "https://example.test");
                const cloned = structuredClone({ who: input.name, tag: u.searchParams.get("tag") });
                const dec = new TextDecoder().decode(new TextEncoder().encode(cloned.who));
                console.log("greeted", dec);
                return { greeting: `hi ${dec} (${cloned.tag})`, ok: true };
            };
            const hang = () => { while (true) {} };
            "#,
        &["greet", "hang"],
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
        StatelessDispatcher::new(cfg, |c| HermesEngine::new(c.clone()), module, sigs).unwrap();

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

    assert_eq!(dispatcher.answer(&greet_call), Reply::Called(Ok(expected)));
    assert_eq!(dispatcher.replacements(), 1);
}
