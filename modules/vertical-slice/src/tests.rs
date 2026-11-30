use crate::*;
use exact_module_doubles::{compare_door_traces, verify_reducer_purity};
use exact_module_receipts::scan_release_artifacts;
use exact_module_schema::closure::{
    solve_closure, AppModulePlan, ArtifactKind, ArtifactPlan, EmbedMode, SymbolRef,
};
use exact_module_schema::codegen::{generate_build_server_json, generate_swift6};
use exact_session_verify::Answers;
use std::path::PathBuf;
use std::process::Command;

#[test]
fn wave1a_vertical_slice_matches_door_alphabet_trace_across_double_fixture_and_real() {
    let view = ViewIncarnation {
        session_id: 1,
        generation: 1,
        view_id: 42,
        incarnation: 1,
    };

    // 1. Binding::Double (L1 reducer)
    let (mut door_double, mut coords_double) = build_door(Target::Macos, Binding::Double);
    let host_double = run_double_scenario(&mut door_double, &mut coords_double, view).unwrap();
    assert_eq!(host_double.state.session["gain"], json!(1.5));
    assert_eq!(
        host_double.state.durable["savedTakes"],
        json!(["save:take-01"])
    );
    assert_eq!(
        host_double.emitted_stream_items["transcript"],
        vec![json!("started:take-01")]
    );
    assert_eq!(
        door_double.snapshots.read(VERTICAL_SLICE_PACKAGE, "gain"),
        Some(&json!(1.5))
    );

    // 2. Binding::Fixture (production core + dev-only edge fake)
    let (mut door_fixture, mut coords_fixture) = build_door(Target::Macos, Binding::Fixture);
    let mut core_fixture = VerticalRecorderCore::new(DevFixtureEdge::default());
    let res_fixture = core_fixture
        .run_canonical_scenario(&mut door_fixture, &mut coords_fixture, view)
        .unwrap();
    assert_eq!(res_fixture["gain"], json!(1.5));
    assert!(core_fixture.edge.destroyed);
    assert!(core_fixture.edge.durable_keys.contains("save:take-01"));

    // 3. Binding::Real (production core + real host edge)
    let (mut door_real, mut coords_real) = build_door(Target::Macos, Binding::Real);
    let mut core_real = VerticalRecorderCore::new(RealHostEdge::default());
    let res_real = core_real
        .run_canonical_scenario(&mut door_real, &mut coords_real, view)
        .unwrap();
    assert_eq!(res_real["gain"], json!(1.5));
    assert!(core_real.edge.destroyed);
    assert!(core_real.edge.durable_keys.contains("save:take-01"));

    // Door-alphabet trace parity across all three bindings (LLP 1172.008 E12)!
    compare_door_traces(door_double.trace(), door_fixture.trace()).unwrap();
    compare_door_traces(door_double.trace(), door_real.trace()).unwrap();

    // Checkpoint restore replay on views: ReplaySafe + CoalesceLatest replay, NEVER Once!
    let replayed = door_real.views.replay_for_restore(view);
    assert_eq!(replayed.len(), 2);
    assert_eq!(replayed[0].command_name, "setOverlay");
    assert_eq!(replayed[1].command_name, "setZoom");
}

#[test]
fn wave1a_vertical_slice_verifies_purity_crash_relaunch_and_session_verify_state_key() {
    let env = StepEnv {
        now_ms: 0,
        target: Target::Ios,
        provider: VERTICAL_SLICE_PROVIDER.into(),
        grants: BTreeSet::from(["media.microphone".into()]),
        binding: Binding::Double,
    };
    let schedule = vec![
        (
            env.clone(),
            ReducerInput::Call {
                request_id: 1,
                operation: "configure".into(),
                args: BTreeMap::from([("sampleRateHz".into(), json!(44_100))]),
            },
        ),
        (
            env.clone(),
            ReducerInput::Call {
                request_id: 2,
                operation: "setGain".into(),
                args: BTreeMap::from([("gain".into(), json!(1.25))]),
            },
        ),
        (
            env,
            ReducerInput::Call {
                request_id: 3,
                operation: "saveTake".into(),
                args: BTreeMap::from([("takeId".into(), json!("take-9"))]),
            },
        ),
    ];
    verify_reducer_purity(&VerticalRecorderReducer, &schedule, 1).unwrap();

    // Verify `session/verify` Answers integration: stateful provider splits state keys on equal visible UI.
    let mut provider = VerifyModuleProvider::new();
    assert!(provider.stateful("checkGain"));
    let k0 = provider.state_key().unwrap();
    let r1 = provider.answer("checkGain", &[]);
    let k1 = provider.state_key().unwrap();
    let r2 = provider.answer("checkGain", &[]);
    let k2 = provider.state_key().unwrap();
    assert_ne!(k0, k1);
    assert_ne!(k1, k2);
    assert_ne!(r1, r2);
    provider.reset();
    assert_eq!(provider.state_key().unwrap(), k0);
}

#[test]
fn wave1a_embed_closure_and_release_scan_hold_cleanly() {
    let schema = vertical_slice_schema();
    schema.validate().unwrap();
    let plan = AppModulePlan {
        app_id: "com.example.recorder".into(),
        target: Target::Ios,
        profile: DistributionProfile::AppStore,
        embed_mode: EmbedMode::EmbedSingleAbi,
        selected_providers: BTreeMap::new(),
        config_values: BTreeMap::new(),
        acknowledged_privileged: BTreeSet::new(),
        artifacts: vec![ArtifactPlan {
            kind: ArtifactKind::MainExecutable,
            id: "Recorder".into(),
            reached_symbols: vec![
                SymbolRef::Operation {
                    package_id: VERTICAL_SLICE_PACKAGE.into(),
                    name: "startTake".into(),
                },
                SymbolRef::View {
                    package_id: VERTICAL_SLICE_PACKAGE.into(),
                    name: "meterView".into(),
                },
            ],
            link_ahead_slices: vec![],
            opted_in_activation_roots: vec![],
        }],
    };
    let closure = solve_closure(&[&schema], &plan).unwrap();
    assert_eq!(
        closure.embed.modules_xcframework.as_deref(),
        Some("ExactModules.xcframework")
    );
    assert!(closure.embed.composition_product);
    assert!(closure
        .embed
        .app_intents_modules
        .contains("VerticalRecorderIntents"));
    assert!(!closure.embed.merged_privacy_entries.is_empty());

    // Release link-map check on production vertical slice symbols passes clean.
    assert!(scan_release_artifacts(
        &[
            "_exact_vertical_recorder_capture",
            "_ExactModules_CallContext"
        ],
        &["PrivacyInfo.xcprivacy", "Metadata.appintents"],
    )
    .is_ok());
}

/// Real Apple Swift 6 (`-swift-version 6 -enable-library-evolution`) compilation check:
/// 1. Compiles `modules/apple-runtime/ExactModules.swift` emitting `ExactModules.swiftinterface`.
/// 2. Compiles the generated Swift 6 vertical-slice stubs + concrete implementation importing
///    `ExactModules.swiftinterface` without recompiling `ExactModules`.
/// 3. Compiles an app-local Swift 6 module against the same `.swiftinterface` boundary (E1, E8, E13).
/// 4. Also verifies multi-ABI toolchain-scoped alias (`ExactModules_abi2026`).
#[cfg(target_os = "macos")]
#[test]
fn seeded_swift6_library_evolution_interface_and_generated_slice_compile_cleanly() {
    let swiftc_ok = Command::new("swiftc")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !swiftc_ok {
        return;
    }

    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let runtime_swift = manifest_dir
        .join("../apple-runtime/ExactModules.swift")
        .canonicalize()
        .expect("ExactModules.swift must exist");

    let tmp = std::env::temp_dir().join(format!("exact-wave1a-swift6-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    for alias in ["ExactModules", "ExactModules_abi2026"] {
        let mod_dir = tmp.join(alias);
        std::fs::create_dir_all(&mod_dir).unwrap();
        let iface_path = mod_dir.join(format!("{alias}.swiftinterface"));
        let mod_path = mod_dir.join(format!("{alias}.swiftmodule"));

        let out = Command::new("swiftc")
            .args([
                "-swift-version",
                "6",
                "-enable-library-evolution",
                "-parse-as-library",
                "-emit-module",
                "-emit-module-path",
                mod_path.to_str().unwrap(),
                "-emit-module-interface-path",
                iface_path.to_str().unwrap(),
                "-module-name",
                alias,
                runtime_swift.to_str().unwrap(),
            ])
            .output()
            .expect("invoke swiftc");
        assert!(
            out.status.success(),
            "ExactModules ({alias}) Swift 6 compile failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(iface_path.exists(), "expected {alias}.swiftinterface");

        // Remove the binary .swiftmodule to PROVE downstream compilation imports ONLY the .swiftinterface!
        std::fs::remove_file(&mod_path).unwrap();

        let schema = vertical_slice_schema();
        let generated = generate_swift6(&schema, VERTICAL_SLICE_NAME, alias).unwrap();
        let gen_path = mod_dir.join("GeneratedSlice.swift");
        std::fs::write(&gen_path, &generated.content).unwrap();

        let app_local = format!(
            "import {alias}\n\
             public final class LocalRecorderImpl: ExactVerticalRecorderCaptureSlice {{\n\
                 public let packageId: String = \"{VERTICAL_SLICE_PACKAGE}\"\n\
                 public let sliceName: String = \"{VERTICAL_SLICE_NAME}\"\n\
                 public init() {{}}\n\
                 public func configure(context: CallContext, args: ExactVerticalRecorder_ConfigureArgs) async throws -> Bool {{\n\
                     try args.validate()\n\
                     return true\n\
                 }}\n\
                 public func startTake(context: CallContext, args: ExactVerticalRecorder_StartTakeArgs) async throws -> TakeSummary {{\n\
                     try args.validate()\n\
                     return TakeSummary(takeId: args.takeId, gain: 1.0)\n\
                 }}\n\
                 public func setGain(context: CallContext, args: ExactVerticalRecorder_SetGainArgs) async throws {{\n\
                     try args.validate()\n\
                 }}\n\
                 public func saveTake(context: CallContext, args: ExactVerticalRecorder_SaveTakeArgs) async throws -> Bool {{\n\
                     try args.validate()\n\
                     return true\n\
                 }}\n\
                 public func destroy(sessionId: UInt64) async {{}}\n\
             }}\n"
        );
        let impl_path = mod_dir.join("LocalRecorderImpl.swift");
        std::fs::write(&impl_path, &app_local).unwrap();

        let typecheck = Command::new("swiftc")
            .args([
                "-swift-version",
                "6",
                "-parse-as-library",
                "-typecheck",
                "-I",
                mod_dir.to_str().unwrap(),
                gen_path.to_str().unwrap(),
                impl_path.to_str().unwrap(),
            ])
            .output()
            .expect("invoke swiftc on generated slice");
        assert!(
            typecheck.status.success(),
            "Generated Swift 6 slice against {alias}.swiftinterface failed:\n{}\n--- generated ---\n{}",
            String::from_utf8_lossy(&typecheck.stderr),
            generated.content
        );

        // Seeded Swift 6 strict-concurrency check: mutable global `static var` is refused under Swift 6!
        let bad_global_path = mod_dir.join("BadGlobal.swift");
        std::fs::write(
            &bad_global_path,
            format!(
                "import {alias}\npublic struct BadMod {{ public static var leakedSession: UInt64 = 0 }}\n"
            ),
        )
        .unwrap();
        let bad_check = Command::new("swiftc")
            .args([
                "-swift-version",
                "6",
                "-parse-as-library",
                "-typecheck",
                "-I",
                mod_dir.to_str().unwrap(),
                bad_global_path.to_str().unwrap(),
            ])
            .output()
            .expect("invoke swiftc on seeded bad global");
        assert!(
            !bad_check.status.success(),
            "Swift 6 strict concurrency must refuse mutable static var (P12, E2)"
        );

        let bsp =
            generate_build_server_json("Recorder", alias, &[mod_dir.to_string_lossy().into()]);
        assert!(bsp.contains(alias));
    }

    let _ = std::fs::remove_dir_all(&tmp);
}
