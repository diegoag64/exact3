use exact_js_api::{BytecodeFormat, CompiledModule, EngineConfig, JsEngine, RuntimeFault};
use exact_js_hermes::{BundleInput, HermesEngine};
use exact_js_ts_build::{build, BuildMode, BuildRequest, BuiltBundle, BundleManifest, Tools};
use exact_plan::Value;
use std::fs;
use std::path::Path;
#[cfg(debug_assertions)]
use std::time::Duration;
use std::time::Instant;

const CLAUSE: &str = "export { label, sumScaled };";
const LABEL: &str = "text\nexport { label, sumScaled };\n/*! still template text";

fn build_fixture(tools: &Tools, mode: BuildMode) -> BuiltBundle {
    let app = tempfile::tempdir().unwrap();
    fs::write(
        app.path().join("app.ts"),
        r#"/*! license fixture
export { label, sumScaled };
/*! nested opening */
import { scale } from './helper';
function keep(text: TemplateStringsArray): string { return text.raw[0]; }
export const label = () => keep`text
export { label, sumScaled };
/*! still template text`;
export const sumScaled = (a: number, b: number) => scale(a) + b;
"#,
    )
    .unwrap();
    fs::write(
        app.path().join("helper.ts"),
        "export const scale = (value: number) => value * 3;",
    )
    .unwrap();
    build(
        tools,
        &BuildRequest {
            app_dir: app.path(),
            entry_file: "app.ts",
            contract_dts: "export interface TypeScriptSources { label(): string; sumScaled(a: number, b: number): number }",
            expected_sources: &["sumScaled".into(), "label".into()],
            dep_root: None,
            grants: Default::default(),
            mode,
        },
    )
    .unwrap()
}

fn answer(
    engine: &mut HermesEngine,
    module: &CompiledModule,
    export: &str,
    args: &[Value],
) -> Result<Value, RuntimeFault> {
    let answer = engine.call_stateless(module, export, args, None)?;
    assert_eq!(answer.engine_crossings, 1);
    Ok(Value::from_bytes(&answer.value_bytes).unwrap())
}

fn input(bundle: &BuiltBundle) -> BundleInput<'_> {
    let clause = bundle.bundle_mjs.export().expect("verified export clause");
    BundleInput::admit(&bundle.bundle_mjs, clause.range.clone(), &clause.bindings).unwrap()
}

fn compile_fixture(
    engine: &HermesEngine,
    body: &str,
    clause: &str,
    bindings: &[(&str, &str)],
) -> Result<CompiledModule, RuntimeFault> {
    let source = format!("{body}\n{clause}");
    let range = body.len() + 1..source.len();
    let bindings: Vec<_> = bindings
        .iter()
        .map(|&(name, local)| (name.into(), local.into()))
        .collect();
    engine.compile_bundle(
        "calls.mjs",
        &BundleInput::admit(&source, range.clone(), &bindings)?,
        Some(range),
    )
}

#[test]
fn import_meta_is_refused_before_web_or_native_publication() {
    let tools = Tools::resolve().unwrap_or_else(|fault| panic!("{fault}"));
    let app = tempfile::tempdir().unwrap();
    fs::write(
        app.path().join("app.ts"),
        "export const here = () => import.meta.url;",
    )
    .unwrap();
    let native = HermesEngine::new(EngineConfig::default()).unwrap();
    for mode in [
        BuildMode::Release,
        BuildMode::Development {
            skip_typecheck: false,
        },
    ] {
        for target in ["web", "native"] {
            let result = build(
                &tools,
                &BuildRequest {
                    app_dir: app.path(),
                    entry_file: "app.ts",
                    contract_dts: "export interface TypeScriptSources { here(): string }",
                    expected_sources: &["here".into()],
                    dep_root: None,
                    grants: Default::default(),
                    mode,
                },
            );
            let fault = match result {
                Err(fault) => fault,
                Ok(bundle) if target == "native" => panic!(
                    "{mode:?} native reached lowering: {:?}",
                    native
                        .compile_bundle(
                            "app.bundle.mjs",
                            &input(&bundle),
                            bundle.manifest.export_range.clone()
                        )
                        .err()
                ),
                Ok(_) => panic!("{mode:?} web received a module with import.meta"),
            };
            assert_eq!(
                fault.code(),
                "contract-ts-admission",
                "{target} {mode:?}: {fault}"
            );
            for expected in [
                "`import.meta`",
                "App logic has no module URL",
                "Pass the URL as an argument",
            ] {
                assert!(
                    fault.message.contains(expected),
                    "{target} {mode:?}: {fault}"
                );
            }
        }
    }
}

#[test]
fn corpus_bundle_lowers_to_a_hostless_hermes_script() {
    let tools = Tools::resolve().unwrap_or_else(|fault| panic!("{fault}"));
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/web-fixture/data");
    let plan = contract::compile_path(&dir.join("app.contract")).unwrap();
    let bundle = build(
        &tools,
        &BuildRequest {
            app_dir: &dir,
            entry_file: "app.ts",
            contract_dts: &contract::typescript(&plan).unwrap(),
            expected_sources: &["countLetters".into()],
            dep_root: None,
            grants: Default::default(),
            mode: BuildMode::Release,
        },
    )
    .unwrap();
    let mut engine = HermesEngine::new(EngineConfig::default()).unwrap();
    let bytecode = engine
        .compile_bundle(
            "app.bundle.mjs",
            &input(&bundle),
            bundle.manifest.export_range.clone(),
        )
        .unwrap();
    assert_eq!(
        answer(
            &mut engine,
            &bytecode,
            "countLetters",
            &[Value::str("banana")]
        ),
        Ok(Value::Number(3.0)),
    );
}

#[test]
fn bundle_runs_from_bytecode_in_release_and_checked_development() {
    let tools = Tools::resolve().unwrap_or_else(|fault| panic!("{fault}"));
    let mut engine = HermesEngine::new(EngineConfig::default()).unwrap();
    for mode in [
        BuildMode::Release,
        BuildMode::Development {
            skip_typecheck: false,
        },
    ] {
        let bundle = build_fixture(&tools, mode);
        assert!(bundle.manifest.tools.checker.is_some());
        assert_eq!(
            bundle
                .bundle_mjs
                .lines()
                .filter(|line| *line == CLAUSE)
                .count(),
            3
        );
        let manifest: BundleManifest = serde_json::from_str(&bundle.manifest_json).unwrap();
        assert_eq!(manifest.exports, ["label", "sumScaled"]);
        let range = manifest.export_range.unwrap();
        let occurrences: Vec<_> = bundle
            .bundle_mjs
            .match_indices(CLAUSE)
            .map(|(start, clause)| start..start + clause.len())
            .collect();
        assert_eq!(occurrences.len(), 3);
        assert_eq!(range, occurrences[1]);
        let module = engine
            .compile_bundle("app.bundle.mjs", &input(&bundle), Some(range.clone()))
            .unwrap();
        assert_eq!(module.format, BytecodeFormat::Hermes);
        assert_eq!(
            answer(
                &mut engine,
                &module,
                "sumScaled",
                &[Value::Number(4.0), Value::Number(6.0)]
            ),
            Ok(Value::Number(18.0))
        );
        assert_eq!(
            answer(&mut engine, &module, "label", &[]),
            Ok(Value::str(LABEL))
        );
        for (mutation, bad) in [
            ("shifted", range.start + 1..range.end + 1),
            ("past end", 0..bundle.bundle_mjs.len() + 1),
            ("template lookalike", occurrences[0].clone()),
            ("licence lookalike", occurrences[2].clone()),
        ] {
            let fault = engine
                .compile_bundle("app.bundle.mjs", &input(&bundle), Some(bad))
                .unwrap_err();
            assert!(
                matches!(&fault, RuntimeFault::InvalidBytecode { detail }
                if detail.contains("must name the parsed export clause")),
                "{mutation}: {fault}"
            );
            println!("{mode:?}, {mutation}: {fault}");
        }
        for fault in [
            engine
                .compile_bundle("app.bundle.mjs", &input(&bundle), None)
                .unwrap_err(),
            engine
                .compile_module("app.bundle.mjs", &bundle.bundle_mjs)
                .unwrap_err(),
        ] {
            assert!(
                matches!(&fault, RuntimeFault::InvalidBytecode { detail }
                if detail.contains("missing export range")),
                "{fault}"
            );
        }
    }
}

fn small_module(engine: &HermesEngine) -> CompiledModule {
    compile_fixture(
        engine,
        "const spin = () => { while (true) {} };\nconst ok = () => 7;",
        "export { spin, ok };",
        &[("spin", "spin"), ("ok", "ok")],
    )
    .unwrap()
}

#[test]
fn malformed_bytecode_is_refused_without_retiring_the_engine() {
    let mut engine = HermesEngine::new(EngineConfig::default()).unwrap();
    let module = small_module(&engine);
    for (reason, mutate) in [
        (
            "magic",
            (|bytes: &mut Vec<u8>| bytes[0] ^= 1) as fn(&mut Vec<u8>),
        ),
        ("truncated", |bytes: &mut Vec<u8>| {
            bytes.truncate(bytes.len() - 1)
        }),
        ("section bounds", |bytes: &mut Vec<u8>| {
            bytes.truncate(128 + 20);
            let len = bytes.len() as u32;
            bytes[32..36].copy_from_slice(&len.to_le_bytes());
        }),
        ("version", |bytes: &mut Vec<u8>| bytes[8] ^= 1),
    ] {
        let mut bad = module.clone();
        mutate(&mut bad.bytes);
        for fault in [
            answer(&mut engine, &bad, "ok", &[]).unwrap_err(),
            engine
                .call_with_detached_buffer(&bad, "ok", None, &[])
                .unwrap_err(),
        ] {
            assert!(
                matches!(&fault, RuntimeFault::InvalidBytecode { detail } if detail.contains(reason)),
                "expected bytecode {reason} refusal, got {fault}"
            );
        }
        assert!(!engine.is_retired());
    }
    assert_eq!(
        answer(&mut engine, &module, "ok", &[]),
        Ok(Value::Number(7.0))
    );
}

#[test]
fn undeclared_prototype_names_are_unknown_exports() {
    let mut engine = HermesEngine::new(EngineConfig::default()).unwrap();
    let module = compile_fixture(
        &engine,
        "const ok = () => Reflect.setPrototypeOf(globalThis.__exact_exports, { inherited: () => 99 });",
        "export { ok };",
        &[("ok", "ok")],
    )
    .unwrap();
    assert_eq!(
        answer(&mut engine, &module, "ok", &[]),
        Ok(Value::Bool(false))
    );
    for name in [
        "toString",
        "constructor",
        "hasOwnProperty",
        "ok\0extra",
        "inherited",
    ] {
        assert_eq!(
            answer(&mut engine, &module, name, &[]),
            Err(RuntimeFault::UnknownExport { name: name.into() })
        );
        let fault = Err(RuntimeFault::UnknownExport { name: name.into() });
        assert_eq!(
            engine.call_with_detached_buffer(&module, name, None, &[]),
            fault
        );
        assert_eq!(
            engine.call_with_detached_buffer(&module, "ok", Some(name), &[]),
            fault
        );
    }
}

#[test]
fn public_bundle_compile_refuses_forbidden_globals() {
    let engine = HermesEngine::new(EngineConfig::default()).unwrap();
    let result = compile_fixture(
        &engine,
        "const f = () => window.location.href;",
        "export { f };",
        &[("f", "f")],
    );
    assert_eq!(
        result.err(),
        Some(RuntimeFault::ForbiddenGlobal {
            name: "window".into()
        }),
        "public bundle compile failed to refuse the forbidden global"
    );
}

#[cfg(debug_assertions)]
#[test]
fn disabled_watchdog_starts_no_threads() {
    let mut engine = HermesEngine::new(EngineConfig {
        runaway_timeout_ms: 0,
        ..EngineConfig::default()
    })
    .unwrap();
    assert_eq!(
        engine.watchdog_thread_starts(),
        0,
        "disabled watchdog started a worker"
    );
    let module = small_module(&engine);
    for calls in [10, 100] {
        let start = Instant::now();
        for _ in 0..calls {
            assert_eq!(
                answer(&mut engine, &module, "ok", &[]),
                Ok(Value::Number(7.0))
            );
        }
        let starts = engine.watchdog_thread_starts();
        println!(
            "{calls} calls with watchdog disabled: {starts} starts in {:?}",
            start.elapsed()
        );
        assert_eq!(starts, 0);
    }
}

#[test]
fn runaway_retires_its_vm_and_a_fresh_one_answers() {
    let config = EngineConfig {
        runaway_timeout_ms: 20,
        ..EngineConfig::default()
    };
    let mut engine = HermesEngine::new(config.clone()).unwrap();
    let module = small_module(&engine);
    assert_eq!(
        answer(&mut engine, &module, "spin", &[]),
        Err(RuntimeFault::TurnTimeout { timeout_ms: 20 })
    );
    #[cfg(debug_assertions)]
    {
        const SCHEDULING_TOLERANCE: Duration = Duration::from_millis(100);
        let budget = Duration::from_millis(config.runaway_timeout_ms);
        let (armed, fired) = engine
            .last_watchdog_signal()
            .expect("native watchdog signal");
        let elapsed = fired.duration_since(armed);
        println!("native watchdog fired {elapsed:?} after arming");
        assert!((budget..=budget + SCHEDULING_TOLERANCE).contains(&elapsed),
            "watchdog fired after {elapsed:?}, expected {budget:?} plus at most {SCHEDULING_TOLERANCE:?}");
    }
    assert!(engine.is_retired());
    assert_eq!(engine.live_vm_count(), 0, "timed-out VM survived the call");
    assert!(matches!(
        answer(&mut engine, &module, "ok", &[]),
        Err(RuntimeFault::EngineRetired { .. })
    ));
    let mut fresh = HermesEngine::new(config).unwrap();
    assert_eq!(
        answer(&mut fresh, &module, "ok", &[]),
        Ok(Value::Number(7.0))
    );
}

#[test]
fn one_millisecond_calls_only_answer_or_time_out() {
    let config = EngineConfig {
        runaway_timeout_ms: 1,
        ..EngineConfig::default()
    };
    let mut engine = HermesEngine::new(config.clone()).unwrap();
    let module = small_module(&engine);
    let mut answers = 0;
    let mut timeouts = 0;
    for index in 0..1_010 {
        let export = if index % 101 == 100 { "spin" } else { "ok" };
        match answer(&mut engine, &module, export, &[]) {
            Ok(value) => {
                assert_eq!(export, "ok");
                assert_eq!(value, Value::Number(7.0));
                answers += 1;
            }
            Err(RuntimeFault::TurnTimeout { timeout_ms: 1 }) => {
                #[cfg(debug_assertions)]
                {
                    let (armed, fired) = engine
                        .last_watchdog_signal()
                        .expect("native watchdog signal");
                    assert!(fired.duration_since(armed) >= Duration::from_millis(1));
                }
                assert!(engine.is_retired());
                assert_eq!(engine.live_vm_count(), 0);
                timeouts += 1;
                engine = HermesEngine::new(config.clone()).unwrap();
            }
            Err(fault) => panic!("unexpected outcome at call {index}: {fault}"),
        }
    }
    assert_eq!(answers + timeouts, 1_010);
    assert!(timeouts >= 10);
    println!("1 ms backstop: {answers} answers and {timeouts} timeouts");
}

#[test]
#[ignore = "warm-call timing reading"]
fn warm_call_median() {
    let mut engine = HermesEngine::new(EngineConfig::default()).unwrap();
    let module = small_module(&engine);
    for _ in 0..20 {
        assert_eq!(
            answer(&mut engine, &module, "ok", &[]),
            Ok(Value::Number(7.0))
        );
    }
    let mut readings = Vec::new();
    for _ in 0..200 {
        let start = Instant::now();
        let result = answer(&mut engine, &module, "ok", &[]);
        readings.push(start.elapsed());
        assert_eq!(result, Ok(Value::Number(7.0)));
    }
    readings.sort_unstable();
    let median = (readings[99] + readings[100]) / 2;
    println!("200 warm stateless calls; median {} ns", median.as_nanos());
}
