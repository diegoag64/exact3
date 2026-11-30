use crate::closure::{
    check_ota_containment, preflight_offline, solve_closure, AppModulePlan, ArtifactKind,
    ArtifactPlan, EmbedMode, OfflinePreflightInputs, SymbolRef, MAX_SIGNED_HEAD_BYTES,
};
use crate::codegen::{
    generate_build_server_json, generate_js_mock_harness, generate_kotlin, generate_rust,
    generate_swift6, generate_typescript_dts, generate_vocab_and_docs,
};
use crate::digest::{target_impl_digest, target_schema_digest, TargetImplInputs};
use crate::support::{DeclaredSupportStatus, HostSupportTable};
use crate::*;
use std::collections::{BTreeMap, BTreeSet};

fn all_targets(supported: &[Target]) -> Vec<TargetSupport> {
    Target::ALL
        .into_iter()
        .map(|t| {
            if supported.contains(&t) {
                TargetSupport {
                    target: t,
                    supported: true,
                    min_os: Some("16.0".into()),
                    refusal_reason: None,
                    binding: Some(format!("binding_{}", t.as_str())),
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                }
            } else {
                TargetSupport {
                    target: t,
                    supported: false,
                    min_os: None,
                    refusal_reason: Some(format!("{} excluded by schema", t.as_str())),
                    binding: None,
                    predicates: vec![],
                    receipt_class: ReceiptClass::Unattended,
                }
            }
        })
        .collect()
}

fn sample_media_schema() -> ModuleSchema {
    ModuleSchema {
        package_id: "@exact/media".into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "Consolidated capture session graph with separate audio and camera slices.".into(),
        allowed_profiles: vec![],
        coordinators: vec![CoordinatorDecl {
            name: "audio-session".into(),
            policy: CoordinatorPolicy::ExclusiveLease,
        }],
        shapes: vec![ShapeDecl {
            name: "TakeReceipt".into(),
            fields: vec![
                FieldDecl {
                    name: "takeId".into(),
                    ty: TypeRef::String {
                        max_bytes: Some(128),
                    },
                    optional: false,
                    doc: "Stable take identifier.".into(),
                },
                FieldDecl {
                    name: "durationMs".into(),
                    ty: TypeRef::Int {
                        min: Some(0),
                        max: Some(86_400_000),
                    },
                    optional: false,
                    doc: "Take length in milliseconds.".into(),
                },
            ],
            doc: "Completed take metadata.".into(),
        }],
        enums: vec![EnumDecl {
            name: "AudioFormat".into(),
            members: vec!["aac".into(), "flac".into(), "pcm".into()],
            doc: "Audio container/codec format.".into(),
        }],
        slices: vec![
            SliceDecl {
                name: "audio".into(),
                link_unit: "exact_media_audio".into(),
                shared_rust_core: Some("exact_media_core".into()),
                host_services: vec!["audio-session".into()],
                grants: vec![GrantSpec::Capability {
                    name: "media.microphone".into(),
                }],
                contributions: vec![BundleContribution::PrivacyManifest {
                    category: "NSPrivacyAccessedAPICategoryDiskSpace".into(),
                    reasons: vec!["E174.1".into()],
                }],
                required_config_keys: vec![],
                doc: "Audio recording and PCM tap.".into(),
            },
            SliceDecl {
                name: "camera".into(),
                link_unit: "exact_media_camera".into(),
                shared_rust_core: None,
                host_services: vec![],
                grants: vec![GrantSpec::Capability {
                    name: "media.camera".into(),
                }],
                contributions: vec![BundleContribution::InfoPlist {
                    key: "NSCameraUsageDescription".into(),
                    value: "Camera capture".into(),
                }],
                required_config_keys: vec![],
                doc: "Live viewfinder and still capture.".into(),
            },
        ],
        providers: vec![ProviderDecl {
            name: "default".into(),
            default_for_targets: vec![Target::Ios, Target::Macos, Target::Android, Target::Web],
            targets: all_targets(&[Target::Ios, Target::Macos, Target::Android, Target::Web]),
            contributions: vec![],
            required_config_keys: vec![],
        }],
        operations: vec![
            OperationDecl {
                name: "startRecording".into(),
                slice: "audio".into(),
                affinity: ExecutionAffinity::Pool,
                sync_from_owner: false,
                args: vec![
                    FieldDecl {
                        name: "sampleRateHz".into(),
                        ty: TypeRef::Int {
                            min: Some(8_000),
                            max: Some(96_000),
                        },
                        optional: false,
                        doc: "Sample rate in Hz.".into(),
                    },
                    FieldDecl {
                        name: "format".into(),
                        ty: TypeRef::Named {
                            name: "AudioFormat".into(),
                        },
                        optional: false,
                        doc: "Encoding format.".into(),
                    },
                ],
                result: TypeRef::Named {
                    name: "TakeReceipt".into(),
                },
                errors: vec!["BUSY".into(), "PERMISSION_DENIED".into()],
                resources: vec![ResourceKey::new("@exact/media", "recorder")],
                coordinators: vec!["audio-session".into()],
                contention: ContentionPolicy::Busy,
                retain_lease_across_callbacks: true,
                callbacks: vec![CallbackDecl {
                    name: "onPrepare".into(),
                    args: vec![],
                    result: TypeRef::Bool,
                    budget_ms: 50,
                    allowed_reentrant_ops: vec!["setGain".into()],
                }],
                durable: Some(RecoveryKind::Idempotent),
                grants: vec![],
                requires_user_activation: false,
                requires_foreground: false,
                doc: "Start an audio take.".into(),
            },
            OperationDecl {
                name: "setGain".into(),
                slice: "audio".into(),
                affinity: ExecutionAffinity::Pool,
                sync_from_owner: false,
                args: vec![FieldDecl {
                    name: "gain".into(),
                    ty: TypeRef::Float {
                        min: Some(0.0),
                        max: Some(2.0),
                    },
                    optional: false,
                    doc: "Linear input gain.".into(),
                }],
                result: TypeRef::Unit,
                errors: vec![],
                resources: vec![ResourceKey::new("@exact/media", "recorder")],
                coordinators: vec![],
                contention: ContentionPolicy::Queue,
                retain_lease_across_callbacks: false,
                callbacks: vec![],
                durable: None,
                grants: vec![],
                requires_user_activation: false,
                requires_foreground: false,
                doc: "Adjust input gain inside or outside prepare callback.".into(),
            },
            OperationDecl {
                name: "takePhoto".into(),
                slice: "camera".into(),
                affinity: ExecutionAffinity::Main,
                sync_from_owner: false,
                args: vec![],
                result: TypeRef::String {
                    max_bytes: Some(256),
                },
                errors: vec!["PERMISSION_DENIED".into()],
                resources: vec![ResourceKey::new("@exact/media", "camera")],
                coordinators: vec![],
                contention: ContentionPolicy::Busy,
                retain_lease_across_callbacks: false,
                callbacks: vec![],
                durable: None,
                grants: vec![],
                requires_user_activation: false,
                requires_foreground: true,
                doc: "Capture a still photo.".into(),
            },
        ],
        published_values: vec![PublishedValueDecl {
            name: "recordingActive".into(),
            slice: "audio".into(),
            ty: TypeRef::Bool,
            doc: "Whether a take is active.".into(),
        }],
        streams: vec![StreamDecl {
            name: "audioLevel".into(),
            slice: "audio".into(),
            item: TypeRef::Float {
                min: Some(0.0),
                max: Some(1.0),
            },
            contract: StreamContract::LatestValue { window_ms: 16 },
            grants: vec![],
            doc: "Normalized microphone meter.".into(),
        }],
        views: vec![ViewDecl {
            name: "viewfinder".into(),
            slice: "camera".into(),
            props: vec![],
            commands: vec![ViewCommandDecl {
                name: "shutter".into(),
                args: vec![],
                replay: ViewReplayPolicy::Once,
                doc: "Trigger one-shot shutter.".into(),
            }],
            events: vec![],
            grants: vec![],
            doc: "Live camera viewfinder.".into(),
        }],
        activation_roots: vec![ActivationRoot {
            id: "audio-boot".into(),
            slice: "audio".into(),
            kind: ActivationKind::Boot,
            prewarm_safe: false,
            delegate_hook: None,
        }],
    }
}

fn sample_maps_schema() -> ModuleSchema {
    ModuleSchema {
        package_id: "@exact/maps".into(),
        kind: ModuleKind::FirstParty,
        version: "0.1.0".into(),
        doc: "Multi-provider map view with alternate link roots.".into(),
        allowed_profiles: vec![],
        coordinators: vec![],
        shapes: vec![],
        enums: vec![],
        slices: vec![SliceDecl {
            name: "core".into(),
            link_unit: "exact_maps_core".into(),
            shared_rust_core: None,
            host_services: vec![],
            grants: vec![],
            contributions: vec![],
            required_config_keys: vec![],
            doc: "Core map camera and overlays.".into(),
        }],
        providers: vec![
            ProviderDecl {
                name: "maplibre".into(),
                default_for_targets: vec![Target::Android, Target::Web],
                targets: all_targets(&[Target::Ios, Target::Macos, Target::Android, Target::Web]),
                contributions: vec![BundleContribution::AndroidMavenRepo {
                    url: "https://repo.maplibre.example/maven".into(),
                }],
                required_config_keys: vec!["styleUrl".into()],
            },
            ProviderDecl {
                name: "google-maps".into(),
                default_for_targets: vec![],
                targets: all_targets(&[Target::Android]),
                contributions: vec![BundleContribution::AndroidPermission {
                    name: "com.google.android.providers.gsf.permission.READ_GSERVICES".into(),
                }],
                required_config_keys: vec!["apiKey".into()],
            },
        ],
        operations: vec![],
        published_values: vec![],
        streams: vec![],
        views: vec![ViewDecl {
            name: "map".into(),
            slice: "core".into(),
            props: vec![],
            commands: vec![ViewCommandDecl {
                name: "fitBounds".into(),
                args: vec![],
                replay: ViewReplayPolicy::ReplaySafe,
                doc: "Fit viewport to bounds.".into(),
            }],
            events: vec![],
            grants: vec![],
            doc: "Native map view.".into(),
        }],
        activation_roots: vec![],
    }
}

#[test]
fn target_schema_digest_isolates_unrelated_targets_and_slices() {
    let mut schema = sample_media_schema();
    schema.validate().unwrap();
    let ios_audio_before = target_schema_digest(&schema, "default", "audio", Target::Ios).unwrap();

    // Mutate Android's target binding and camera slice: iOS audio digest MUST remain identical (E7).
    schema.providers[0]
        .targets
        .iter_mut()
        .find(|t| t.target == Target::Android)
        .unwrap()
        .binding = Some("binding_android_v2".into());
    schema.operations[2].doc = "Updated camera photo doc".into();

    let ios_audio_after_unrelated =
        target_schema_digest(&schema, "default", "audio", Target::Ios).unwrap();
    assert_eq!(ios_audio_before, ios_audio_after_unrelated);

    // Mutate an iOS audio operation: iOS audio digest MUST change.
    schema.operations[0].args[0].ty = TypeRef::Int {
        min: Some(16_000),
        max: Some(96_000),
    };
    let ios_audio_after_change =
        target_schema_digest(&schema, "default", "audio", Target::Ios).unwrap();
    assert_ne!(ios_audio_before, ios_audio_after_change);
}

#[test]
fn target_impl_digest_tracks_generated_bindings_not_tool_binary() {
    let mut inputs = TargetImplInputs {
        compiler_sdk_tuple: "swift-6.4:ios-26.0:arm64".into(),
        ..Default::default()
    };
    inputs
        .impl_files
        .insert("Audio.swift".into(), b"struct Audio {}".to_vec());
    inputs.generated_bindings.insert(
        "ExactMedia_audio.swift".into(),
        b"protocol Slice {}".to_vec(),
    );
    let d1 = target_impl_digest(&inputs);
    let d2 = target_impl_digest(&inputs);
    assert_eq!(d1, d2);
    assert_eq!(d1.len(), 64);

    inputs.generated_bindings.insert(
        "ExactMedia_audio.swift".into(),
        b"protocol Slice { func f() }".to_vec(),
    );
    assert_ne!(d1, target_impl_digest(&inputs));
}

#[test]
fn seeded_schema_validation_refuses_sync_main_reentrant_expansion_and_missing_binding() {
    // Seed 1: owner sync call to main-bound op (E2).
    let mut s1 = sample_media_schema();
    s1.operations[2].sync_from_owner = true;
    let errs = s1.validate().unwrap_err();
    assert!(
        errs.iter()
            .any(|e| e.code == "module.schema.sync-main-call"),
        "{errs:?}"
    );

    // Seed 2: reentrant callback target expanding resources outside outer op's set (E2).
    let mut s2 = sample_media_schema();
    s2.operations[0].callbacks[0]
        .allowed_reentrant_ops
        .push("takePhoto".into());
    let errs = s2.validate().unwrap_err();
    assert!(
        errs.iter()
            .any(|e| e.code == "module.schema.reentrant-resource-expansion"),
        "{errs:?}"
    );

    // Seed 3: supported target with missing implementation binding (E3/E7).
    let mut s3 = sample_media_schema();
    s3.providers[0]
        .targets
        .iter_mut()
        .find(|t| t.target == Target::Ios)
        .unwrap()
        .binding = None;
    let errs = s3.validate().unwrap_err();
    assert!(
        errs.iter()
            .any(|e| e.code == "module.schema.missing-binding"),
        "{errs:?}"
    );
}

#[test]
fn host_support_table_is_pure_source_derived_and_distinguishes_declared_refusals() {
    let media = sample_media_schema();
    let t1 = HostSupportTable::generate(&[&media]).unwrap();
    let t2 = HostSupportTable::generate(&[&media]).unwrap();
    assert_eq!(t1, t2);
    let ios = t1
        .lookup("@exact/media", "default", "audio", Target::Ios)
        .unwrap();
    assert!(matches!(
        ios.status,
        DeclaredSupportStatus::Supported { .. }
    ));
    let linux = t1
        .lookup("@exact/media", "default", "audio", Target::Linux)
        .unwrap();
    assert!(matches!(
        linux.status,
        DeclaredSupportStatus::DeclaredRefusal { .. }
    ));
    assert!(t1
        .evaluate_declared_support(
            "@exact/media",
            "default",
            "audio",
            Target::Linux,
            &BTreeMap::new()
        )
        .is_err());
}

#[test]
fn closure_isolates_audio_slice_and_maplibre_provider_and_checks_e14_containment() {
    let media = sample_media_schema();
    let maps = sample_maps_schema();

    // Audio-only @exact/media + MapLibre on Android: zero camera grant, zero Google Maps config/perm!
    let mut cfg = BTreeMap::new();
    cfg.insert(
        "@exact/maps".into(),
        BTreeMap::from([("styleUrl".into(), "https://tiles.example/style.json".into())]),
    );
    let plan = AppModulePlan {
        app_id: "com.example.audio".into(),
        target: Target::Android,
        profile: DistributionProfile::Play,
        embed_mode: EmbedMode::EmbedMultiAbi {
            toolchain_abi: "abi2026".into(),
        },
        selected_providers: BTreeMap::new(), // picks default MapLibre on Android
        config_values: cfg,
        acknowledged_privileged: BTreeSet::new(),
        artifacts: vec![ArtifactPlan {
            kind: ArtifactKind::MainExecutable,
            id: "main".into(),
            reached_symbols: vec![
                SymbolRef::Operation {
                    package_id: "@exact/media".into(),
                    name: "startRecording".into(),
                },
                SymbolRef::View {
                    package_id: "@exact/maps".into(),
                    name: "map".into(),
                },
            ],
            link_ahead_slices: vec![],
            opted_in_activation_roots: vec![],
        }],
    };
    let resolved = solve_closure(&[&media, &maps], &plan).unwrap();

    // Zero camera unit, zero camera grant, zero Google Maps permission.
    assert!(resolved.linked_slices.iter().all(|s| s.slice != "camera"));
    assert!(resolved
        .linked_slices
        .iter()
        .all(|s| s.provider != "google-maps"));
    assert!(!resolved.grants.contains(&GrantSpec::Capability {
        name: "media.camera".into()
    }));
    assert!(resolved.grants.contains(&GrantSpec::Capability {
        name: "media.microphone".into()
    }));
    assert_eq!(resolved.embed.swift_module_alias, "ExactModules_abi2026");
    assert_eq!(
        resolved.embed.modules_xcframework.as_deref(),
        Some("ExactModules_abi2026.xcframework")
    );

    // E14 containment: dropping a call inside the linked envelope is admissible.
    let mut dropped = resolved.artifact_surfaces.clone();
    dropped[0].entries.retain(|e| e.symbol_name != "setGain");
    assert!(check_ota_containment(&resolved.artifact_surfaces, &dropped).is_ok());

    // Seeded E14 violation 1: reaching an unlinked camera symbol is refused.
    let mut unlinked = resolved.artifact_surfaces.clone();
    unlinked[0].entries.insert(crate::closure::SurfaceEntry {
        package_id: "@exact/media".into(),
        provider: "default".into(),
        slice: "camera".into(),
        symbol_kind: "operation".into(),
        symbol_name: "takePhoto".into(),
        target_schema_digest: "0".repeat(64),
    });
    let err = check_ota_containment(&resolved.artifact_surfaces, &unlinked).unwrap_err();
    assert!(err[0].reason.contains("not linked"), "{err:?}");

    // Seeded E14 violation 2: altered target_schema_digest on a linked symbol is refused.
    let mut altered = resolved.artifact_surfaces.clone();
    let mut entry = altered[0].entries.iter().next().unwrap().clone();
    altered[0].entries.clear();
    entry.target_schema_digest = "f".repeat(64);
    altered[0].entries.insert(entry);
    let err = check_ota_containment(&resolved.artifact_surfaces, &altered).unwrap_err();
    assert!(
        err[0].reason.contains("changed target_schema_digest"),
        "{err:?}"
    );
}

#[test]
fn seeded_closure_refuses_store_profile_for_direct_only_module_and_defers_boot_prewarm() {
    let mut updater = sample_media_schema();
    updater.package_id = "@exact/desktop-update".into();
    updater.allowed_profiles = vec![DistributionProfile::Direct];

    let base_plan = AppModulePlan {
        app_id: "com.example.app".into(),
        target: Target::Ios,
        profile: DistributionProfile::AppStore,
        embed_mode: EmbedMode::EmbedSingleAbi,
        selected_providers: BTreeMap::new(),
        config_values: BTreeMap::new(),
        acknowledged_privileged: BTreeSet::new(),
        artifacts: vec![ArtifactPlan {
            kind: ArtifactKind::MainExecutable,
            id: "main".into(),
            reached_symbols: vec![],
            link_ahead_slices: vec![],
            opted_in_activation_roots: vec![("@exact/desktop-update".into(), "audio-boot".into())],
        }],
    };
    let errs = solve_closure(&[&updater], &base_plan).unwrap_err();
    assert!(
        errs.iter()
            .any(|e| e.code == "module.closure.profile-refused"),
        "{errs:?}"
    );

    // Under Direct profile, boot activation root with prewarm_safe = false defers past ActivePrewarm=1 on iOS.
    let mut direct_plan = base_plan;
    direct_plan.profile = DistributionProfile::Direct;
    let resolved = solve_closure(&[&updater], &direct_plan).unwrap();
    assert_eq!(resolved.activations.len(), 1);
    assert!(resolved.activations[0].deferred_past_prewarm);
}

#[test]
fn seeded_offline_preflight_refuses_bad_cert_missing_arm64_and_oversized_head() {
    let media = sample_media_schema();
    let plan = AppModulePlan {
        app_id: "com.example.app".into(),
        target: Target::Ios,
        profile: DistributionProfile::AppStore,
        embed_mode: EmbedMode::Standalone,
        selected_providers: BTreeMap::new(),
        config_values: BTreeMap::new(),
        acknowledged_privileged: BTreeSet::new(),
        artifacts: vec![ArtifactPlan {
            kind: ArtifactKind::MainExecutable,
            id: "main".into(),
            reached_symbols: vec![SymbolRef::Operation {
                package_id: "@exact/media".into(),
                name: "startRecording".into(),
            }],
            link_ahead_slices: vec![],
            opted_in_activation_roots: vec![],
        }],
    };
    let closure = solve_closure(&[&media], &plan).unwrap();
    let good = OfflinePreflightInputs {
        target: Target::Ios,
        cert_valid: true,
        cert_expired: false,
        cert_revoked_cached: false,
        provisioning_entitlements: BTreeSet::new(),
        has_app_icon: true,
        has_arm64_required_device_cap: true,
        has_privacy_manifest: true,
        has_gradle_lockfile: false,
        signed_head_bytes: MAX_SIGNED_HEAD_BYTES,
    };
    assert!(preflight_offline(&closure, &good).is_ok());

    let bad = OfflinePreflightInputs {
        cert_expired: true,
        has_arm64_required_device_cap: false,
        signed_head_bytes: MAX_SIGNED_HEAD_BYTES + 1,
        ..good
    };
    let errs = preflight_offline(&closure, &bad).unwrap_err();
    let codes: BTreeSet<&str> = errs.iter().map(|e| e.code).collect();
    assert!(codes.contains("preflight.signing-cert"));
    assert!(codes.contains("preflight.arm64-capability"));
    assert!(codes.contains("preflight.signed-head-size"));
}

#[test]
fn codegen_emits_typed_swift6_kotlin_rust_ts_vocab_and_bsp_without_untyped_dicts() {
    let media = sample_media_schema();
    let swift = generate_swift6(&media, "audio", "ExactModules").unwrap();
    assert!(swift.content.contains("import ExactModules"));
    assert!(swift.content.contains("Sendable"));
    assert!(swift.content.contains("context: CallContext"));
    assert!(!swift.content.contains("[String: Any]"));
    assert!(!swift.content.contains("static var"));

    let kotlin = generate_kotlin(&media, "audio").unwrap();
    assert!(kotlin.content.contains("context: CallContext"));
    assert!(!kotlin.content.contains("JSONObject"));

    let rust = generate_rust(&media, "audio").unwrap();
    assert!(rust.content.contains("#![forbid(unsafe_code)]"));
    assert!(rust.content.contains("pub fn validate(&self)"));

    let dts = generate_typescript_dts(&media);
    assert!(dts.content.contains("declare module \"@exact/media\""));
    let mock = generate_js_mock_harness(&media);
    assert!(mock.content.contains("createMock"));

    let (vocab, docs) = generate_vocab_and_docs(&media);
    assert!(vocab.iter().any(|v| v.name == "startRecording"));
    assert!(docs.contains("`startRecording`"));

    let bsp = generate_build_server_json("Recorder", "ExactModules", &["modules/audio".into()]);
    assert!(bsp.contains("\"bspVersion\": \"2.0\""));
    assert!(bsp.contains("ExactModules"));
}
