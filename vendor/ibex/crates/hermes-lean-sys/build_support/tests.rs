#[cfg(test)]
mod internal_tests {
    use super::*;

    #[test]
    fn a_receipt_free_layout_offers_no_lean_archive() {
        let temporary = tempfile::tempdir().expect("temporary directory");
        let root = temporary.path().join("legacy");
        fs::create_dir_all(root.join("hermes-headers")).expect("headers");
        fs::create_dir_all(root.join("macos-static")).expect("lib");
        fs::write(root.join("macos-static/libhermesvm_a.a"), b"full").expect("full");
        fs::write(root.join("macos-static/libhermesvmlean_a.a"), b"lean").expect("lean");
        let layout = install_layout(
            root.clone(),
            "aarch64-apple-darwin",
            InstallOrigin::Override,
        );
        assert_eq!(authenticated_lean_archive(&layout), None);

        fs::write(root.join("hermes-input-receipt.json"), b"{}").expect("receipt marker");
        assert_eq!(
            authenticated_lean_archive(&layout),
            Some(root.join("macos-static/libhermesvmlean_a.a")),
            "with a receipt, validate_receipt has authenticated the lean archive"
        );
    }

    fn write_v2_receipt(
        root: &Path,
        target: &str,
        engine_binary: &str,
        engine_digest: &str,
        compiler_digest: &str,
        bytecode_version: u64,
    ) {
        let mut receipt: serde_json::Value =
            serde_json::from_str(include_str!("../testdata/receipt-v2-valid.json"))
                .expect("shared receipt fixture");
        receipt["target"] = serde_json::Value::String(target.to_owned());
        receipt["engine"]["binary"] = serde_json::Value::String(engine_binary.to_owned());
        receipt["engine"]["binaryDigest"] = serde_json::Value::String(engine_digest.to_owned());
        receipt["compiler"]["digest"] = serde_json::Value::String(compiler_digest.to_owned());
        receipt["bytecode"]["version"] = serde_json::Value::from(bytecode_version);
        receipt["archives"] = serde_json::json!([
            { "path": engine_binary, "digest": engine_digest }
        ]);
        fs::write(
            root.join("hermes-input-receipt.json"),
            serde_json::to_vec_pretty(&receipt).expect("receipt JSON"),
        )
        .expect("receipt");
    }

    fn write_linux_v3_fixture(root: &Path) -> (InstallLayout, String) {
        for directory in ["include", "lib", "bin", "share/icu"] {
            fs::create_dir_all(root.join(directory)).expect("fixture directory");
        }
        let files = [
            ("lib/libboost_context.a", b"boost".as_slice()),
            ("lib/libjsi.a", b"jsi".as_slice()),
            ("lib/libhermesvm_a.a", b"engine".as_slice()),
            ("lib/libicudata-full.a", b"full data".as_slice()),
            ("lib/libicudata-en.a", b"English data".as_slice()),
            ("lib/libicudata.a", b"trimmed data".as_slice()),
            ("lib/libicui18n.a", b"i18n code".as_slice()),
            ("lib/libicuuc.a", b"unicode code".as_slice()),
            ("bin/hermesc", b"compiler".as_slice()),
            ("include/sentinel.h", b"header".as_slice()),
        ];
        for (path, bytes) in files {
            fs::write(root.join(path), bytes).expect("fixture file");
        }
        fs::write(
            root.join("share/icu/filters-root-en.json"),
            include_bytes!("../../../scripts/icu74-filter-root-en.json"),
        )
        .expect("pinned filter");
        fs::write(
            root.join("share/icu/filters-en-intl.json"),
            include_bytes!("../../../scripts/icu74-filter-en-intl.json"),
        )
        .expect("pinned English-Intl filter");

        let digest = |path: &str| digest_file(&root.join(path)).expect("fixture digest");
        let engine_digest = digest("lib/libhermesvm_a.a");
        let receipt = serde_json::json!({
            "schema": receipt_schema::SCHEMA,
            "upstream": {
                "artifact": "facebook/hermes",
                "sourceCommit": receipt_schema::SOURCE_COMMIT,
                "sourceRef": "hermes-v260318099.0.4",
                "sourceVersion": "260318099.0.4"
            },
            "patchSet": {
                "digest": receipt_schema::EMPTY_PATCH_SET,
                "applied": []
            },
            "target": "aarch64-unknown-linux-gnu",
            "profile": "release",
            "build": { "flags": [
                "-DHERMES_ENABLE_INTL=false",
                "-DHERMES_UNICODE_LITE=false"
            ] },
            "bytecode": { "version": 99 },
            "compiler": {
                "binary": "bin/hermesc",
                "digest": digest("bin/hermesc")
            },
            "engine": {
                "binary": "lib/libhermesvm_a.a",
                "binaryDigest": engine_digest,
                "variant": "release"
            },
            "archives": [
                { "path": "lib/libboost_context.a", "digest": digest("lib/libboost_context.a") },
                { "path": "lib/libhermesvm_a.a", "digest": digest("lib/libhermesvm_a.a") },
                { "path": "lib/libicudata-en.a", "digest": digest("lib/libicudata-en.a") },
                { "path": "lib/libicudata-full.a", "digest": digest("lib/libicudata-full.a") },
                { "path": "lib/libicudata.a", "digest": digest("lib/libicudata.a") },
                { "path": "lib/libicui18n.a", "digest": digest("lib/libicui18n.a") },
                { "path": "lib/libicuuc.a", "digest": digest("lib/libicuuc.a") },
                { "path": "lib/libjsi.a", "digest": digest("lib/libjsi.a") }
            ],
            "headers": [
                { "path": "include/sentinel.h", "digest": digest("include/sentinel.h") }
            ],
            "icu": {
                "upstream": {
                    "artifact": "unicode-org/icu",
                    "sourceCommit": receipt_schema::ICU_SOURCE_COMMIT,
                    "sourceRef": "release-74-2",
                    "sourceVersion": "74.2"
                },
                "codeArchives": ["lib/libicui18n.a", "lib/libicuuc.a"],
                "data": {
                    "trimmed": {
                        "archive": "lib/libicudata.a",
                        "filter": {
                            "path": "share/icu/filters-root-en.json",
                            "digest": receipt_schema::ICU_TRIMMED_FILTER_DIGEST
                        }
                    },
                    "en": {
                        "archive": "lib/libicudata-en.a",
                        "filter": {
                            "path": "share/icu/filters-en-intl.json",
                            "digest": receipt_schema::ICU_EN_FILTER_DIGEST
                        }
                    },
                    "full": { "archive": "lib/libicudata-full.a" }
                }
            },
            "linkDirectives": [
                "rustc-link-search=native=lib",
                "rustc-link-lib=static=hermesvm_a",
                "rustc-link-lib=static=icui18n",
                "rustc-link-lib=static=icuuc",
                "rustc-link-lib=static=icudata"
            ]
        });
        fs::write(
            root.join("hermes-input-receipt.json"),
            serde_json::to_vec_pretty(&receipt).expect("receipt JSON"),
        )
        .expect("receipt");
        (
            install_layout(
                root.to_path_buf(),
                "aarch64-unknown-linux-gnu",
                InstallOrigin::Bundle,
            ),
            engine_digest,
        )
    }

    #[test]
    fn linux_layout_and_receipt_require_and_authenticate_all_icu_data_variants() {
        let temporary = tempfile::tempdir().expect("temporary directory");
        let (layout, engine_digest) = write_linux_v3_fixture(temporary.path());
        validate_layout(&layout, false).expect("complete Linux layout");
        validate_receipt(
            &layout,
            &temporary.path().join("bin/hermesc"),
            true,
            &engine_digest,
            "99",
        )
        .expect("receipt authenticates all ICU data variants");

        fs::write(
            temporary.path().join("lib/libicudata-full.a"),
            b"tampered full data",
        )
        .expect("tamper full data");
        let error = validate_receipt(
            &layout,
            &temporary.path().join("bin/hermesc"),
            true,
            &engine_digest,
            "99",
        )
        .expect_err("tampered full data is refused even when trimmed is selected");
        assert!(error.contains("full ICU data archive digest"), "{error}");

        fs::remove_file(temporary.path().join("lib/libicudata-full.a")).expect("remove full data");
        let error = validate_layout(&layout, false).expect_err("all data variants are required");
        assert!(error.contains("full ICU data archive"), "{error}");

        fs::write(temporary.path().join("lib/libicudata-full.a"), b"full data")
            .expect("restore full data");
        fs::remove_file(temporary.path().join("lib/libicudata-en.a"))
            .expect("remove English-Intl data");
        let error = validate_layout(&layout, false).expect_err("English tier is required");
        assert!(error.contains("English-Intl ICU data archive"), "{error}");
    }

    #[test]
    fn android_link_order_matches_receipt_for_each_vm_and_data_tier() {
        // Link directives from the published v5 Android receipt.
        let receipt = serde_json::json!({"linkDirectives": [
            "rustc-link-search=native=lib",
            "rustc-link-lib=static=hermesvm_a",
            "rustc-link-lib=static=jsi",
            "rustc-link-lib=static=boost_context",
            "rustc-link-lib=static=icui18n",
            "rustc-link-lib=static=icuuc",
            "rustc-link-lib=static=icudata",
            "rustc-link-lib=c++_static",
            "rustc-link-lib=c++abi",
            "rustc-link-lib=log",
            "rustc-link-lib=dl",
            "rustc-link-lib=m",
        ]});
        for vm in ["hermesvm_a", "hermesvmlean_a"] {
            let archives: Vec<_> = [vm, "jsi", "boost_context"]
                .into_iter()
                .map(|library| {
                    let path = Path::new("lib").join(format!("lib{library}.a"));
                    PreparedLinkArchive {
                        library: library.into(),
                        source: path.clone(),
                        linked: path,
                        source_digest: None,
                        derivative_digest: None,
                    }
                })
                .collect();
            for data in ["icudata", "icudata-en", "icudata-full"] {
                let expected: Vec<_> = receipt["linkDirectives"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|line| {
                        line.as_str()
                            .unwrap()
                            .replace("static=hermesvm_a", &format!("static={vm}"))
                            .replace("static=icudata", &format!("static={data}"))
                    })
                    .collect();
                assert_eq!(
                    native_link_lines(
                        "android",
                        "unknown",
                        &archives,
                        Some((Path::new("lib"), data))
                    ),
                    expected
                );
            }
        }
        assert_eq!(
            native_link_lines(
                "android",
                "unknown",
                &[],
                Some((Path::new("lib"), "icudata-en"))
            ),
            [
                "rustc-link-search=native=lib",
                "rustc-link-lib=static=icui18n",
                "rustc-link-lib=static=icuuc",
                "rustc-link-lib=static=icudata-en"
            ]
        );
        assert!(native_link_lines("android", "unknown", &[], None).is_empty());
    }

    #[test]
    fn android_receipt_selects_intl_and_authenticates_english_data() {
        let temporary = tempfile::tempdir().expect("temporary directory");
        let root = temporary.path();
        let (_, engine_digest) = write_linux_v3_fixture(root);
        let path = root.join("hermes-input-receipt.json");
        let mut receipt: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        receipt["target"] = "aarch64-linux-android".into();
        receipt["build"]["flags"] =
            serde_json::json!(["-DANDROID_PLATFORM=android-29", "-DHERMES_ENABLE_INTL=true"]);
        let save = |value: &serde_json::Value| {
            fs::write(&path, serde_json::to_vec(value).unwrap()).unwrap()
        };
        save(&receipt);
        let layout = install_layout(
            root.to_path_buf(),
            "aarch64-linux-android",
            InstallOrigin::Override,
        );
        validate_layout(&layout, false).expect("complete Android ICU layout");
        let check = || {
            validate_receipt(
                &layout,
                &root.join("bin/hermesc"),
                true,
                &engine_digest,
                "99",
            )
        };
        check().expect("Android authenticates the same ICU tiers as Linux");
        fs::write(root.join("lib/libicudata-en.a"), b"tampered English data").unwrap();
        assert!(check()
            .unwrap_err()
            .contains("English-Intl ICU data archive digest"));
        fs::remove_file(root.join("lib/libicudata-en.a")).unwrap();
        assert!(validate_layout(&layout, false)
            .unwrap_err()
            .contains("English-Intl ICU data archive"));
        fs::write(root.join("lib/libicudata-en.a"), b"English data").unwrap();
        receipt["build"]["flags"][0] = "-DANDROID_PLATFORM=android-30".into();
        save(&receipt);
        let api30_layout = install_layout(
            root.to_path_buf(),
            "aarch64-linux-android",
            InstallOrigin::Override,
        );
        assert_eq!(api30_layout.icu_en_data_archive, layout.icu_en_data_archive);
        validate_layout(&api30_layout, false).expect("API 30 layout");
        validate_receipt(
            &api30_layout,
            &root.join("bin/hermesc"),
            true,
            &engine_digest,
            "99",
        )
        .expect("Intl is independent of the minimum API");
        receipt["build"]["flags"][0] = "-DANDROID_PLATFORM=android-29".into();
        receipt["build"]["flags"][1] = "-DHERMES_ENABLE_INTL=false".into();
        save(&receipt);
        let layout = install_layout(
            root.to_path_buf(),
            "aarch64-linux-android",
            InstallOrigin::Override,
        );
        assert!(layout.icu_en_data_archive.is_none());
        validate_receipt(
            &layout,
            &root.join("bin/hermesc"),
            true,
            &engine_digest,
            "99",
        )
        .expect("receipt with ICU data and Intl disabled");
        validate_bundle_files(&layout).expect("complete bundle with Intl disabled");
        fs::remove_file(root.join("lib/libicudata-en.a")).unwrap();
        validate_layout(&layout, false).expect("disabled Intl links only base data");
        assert!(validate_bundle_files(&layout)
            .unwrap_err()
            .contains("libicudata-en.a"));
    }

    #[cfg(unix)]
    #[test]
    fn candidate_special_files_are_rejected_without_blocking() {
        use std::os::unix::{fs::symlink, net::UnixListener};
        use std::sync::mpsc;
        use std::time::Duration;

        for relative in ["include/sentinel.h", "hermes-input-receipt.json"] {
            for kind in ["fifo", "directory", "socket", "symlink"] {
                let temporary = tempfile::tempdir().unwrap();
                let root = temporary.path().to_path_buf();
                write_linux_v3_fixture(&root);
                let receipt_path = root.join("hermes-input-receipt.json");
                let mut receipt: serde_json::Value =
                    serde_json::from_slice(&fs::read(&receipt_path).unwrap()).unwrap();
                receipt["target"] = "aarch64-linux-android".into();
                fs::write(&receipt_path, serde_json::to_vec(&receipt).unwrap()).unwrap();
                let host = ValidatedHostBundle {
                    root: root.clone(),
                    hermesc: root.join("bin/hermesc"),
                    bytecode_version: "99".into(),
                };
                validate_target_bundle(root.clone(), "aarch64-linux-android", &host, false)
                    .expect("regular candidate");
                let path = root.join(relative);
                fs::rename(&path, root.join("original")).unwrap();
                let _socket = match kind {
                    "fifo" => {
                        assert!(std::process::Command::new("mkfifo")
                            .arg(&path)
                            .status()
                            .unwrap()
                            .success());
                        None
                    }
                    "directory" => {
                        fs::create_dir(&path).unwrap();
                        None
                    }
                    "socket" => Some(UnixListener::bind(&path).unwrap()),
                    "symlink" => {
                        symlink(root.join("original"), &path).unwrap();
                        None
                    }
                    _ => unreachable!(),
                };
                let (send, receive) = mpsc::channel();
                let worker = std::thread::spawn(move || {
                    let result =
                        validate_target_bundle(root, "aarch64-linux-android", &host, false);
                    let _ = send.send(result);
                });
                // Bound a blocked open; a FIFO deliberately has no writer.
                let result = receive
                    .recv_timeout(Duration::from_secs(5))
                    .unwrap_or_else(|_| {
                        panic!("candidate validation blocked on {kind} {relative}")
                    });
                worker.join().unwrap();
                assert!(result.is_err(), "accepted {kind} {relative}");
            }
        }
    }

    #[test]
    fn android_published_bundle_needs_no_intl_data() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path();
        let (_, engine_digest) = write_linux_v3_fixture(root);
        let path = root.join("hermes-input-receipt.json");
        let mut receipt: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        receipt["target"] = "aarch64-linux-android".into();
        receipt["build"]["flags"] = serde_json::json!([
            "-DANDROID_PLATFORM=android-30",
            "-DHERMES_ENABLE_INTL=false"
        ]);
        receipt.as_object_mut().unwrap().remove("icu");
        for name in ["lib/libicudata-en.a", "lib/libicudata-full.a"] {
            fs::remove_file(root.join(name)).unwrap();
            receipt["archives"]
                .as_array_mut()
                .unwrap()
                .retain(|entry| entry["path"] != name);
        }
        fs::write(&path, serde_json::to_vec(&receipt).unwrap()).unwrap();
        let layout = install_layout(
            root.to_path_buf(),
            "aarch64-linux-android",
            InstallOrigin::Override,
        );
        validate_layout(&layout, false).unwrap();
        validate_receipt(
            &layout,
            &root.join("bin/hermesc"),
            true,
            &engine_digest,
            "99",
        )
        .unwrap();
        assert!(layout.icu_en_data_archive.is_none());
        assert!(layout.icu_data_archive.is_some());
        validate_bundle_files(&layout).expect("complete published bundle");
        for name in ["icudata", "icui18n", "icuuc", "jsi", "boost_context"] {
            let mut incomplete = receipt.clone();
            let archive = format!("lib/lib{name}.a");
            incomplete["archives"]
                .as_array_mut()
                .unwrap()
                .retain(|entry| entry["path"] != archive);
            fs::write(&path, serde_json::to_vec(&incomplete).unwrap()).unwrap();
            let error = validate_bundle_files(&layout).expect_err("every link input must be bound");
            assert!(error.contains(&archive), "{error}");
        }
        receipt["build"]["flags"][1] = "-DHERMES_ENABLE_INTL=true".into();
        fs::write(&path, serde_json::to_vec(&receipt).unwrap()).unwrap();
        assert!(validate_receipt(
            &layout,
            &root.join("bin/hermesc"),
            true,
            &engine_digest,
            "99"
        )
        .unwrap_err()
        .contains("English ICU data"));
    }

    #[test]
    fn published_layout_requires_a_v2_receipt_even_for_an_override() {
        let temporary = tempfile::tempdir().expect("temporary directory");
        let root = temporary.path();
        fs::create_dir_all(root.join("include")).expect("include directory");
        fs::create_dir_all(root.join("lib")).expect("lib directory");
        fs::write(root.join("lib/libhermesvm_a.a"), b"engine").expect("engine archive");
        let layout = install_layout(
            root.to_path_buf(),
            "aarch64-apple-darwin",
            InstallOrigin::Override,
        );

        let error = validate_receipt(
            &layout,
            &root.join("bin/hermesc"),
            true,
            "sha256-unused",
            "96",
        )
        .expect_err("published layout without a receipt must fail");
        assert!(error.contains("missing"), "{error}");
    }

    #[test]
    fn receipt_refuses_a_different_selected_compiler() {
        let temporary = tempfile::tempdir().expect("temporary directory");
        let root = temporary.path();
        fs::create_dir_all(root.join("include")).expect("include directory");
        fs::create_dir_all(root.join("lib")).expect("lib directory");
        fs::create_dir_all(root.join("bin")).expect("bin directory");
        fs::write(root.join("lib/libhermesvm_a.a"), b"engine").expect("engine archive");
        fs::write(root.join("bin/hermesc"), b"selected compiler").expect("compiler");
        let engine_digest = digest_file(&root.join("lib/libhermesvm_a.a")).expect("digest");
        write_v2_receipt(
            root,
            "aarch64-apple-darwin",
            "lib/libhermesvm_a.a",
            &engine_digest,
            &format!("sha256-{}", "0".repeat(64)),
            96,
        );
        let layout = install_layout(
            root.to_path_buf(),
            "aarch64-apple-darwin",
            InstallOrigin::Bundle,
        );

        let error = validate_receipt(
            &layout,
            &root.join("bin/hermesc"),
            true,
            &engine_digest,
            "96",
        )
        .expect_err("compiler mismatch must fail");
        assert!(error.contains("different compiler"), "{error}");
    }

    #[cfg(unix)]
    #[test]
    fn compiler_digest_is_checked_before_hermesc_executes() {
        use std::os::unix::fs::PermissionsExt;

        let temporary = tempfile::tempdir().expect("temporary directory");
        let root = temporary.path();
        fs::create_dir_all(root.join("include")).expect("include directory");
        fs::create_dir_all(root.join("lib")).expect("library directory");
        fs::create_dir_all(root.join("bin")).expect("compiler directory");
        fs::write(root.join("lib/libhermesvm_a.a"), b"engine").expect("engine archive");
        let marker = root.join("executed");
        let compiler = root.join("bin/hermesc");
        fs::write(
            &compiler,
            format!(
                "#!/bin/sh\ntouch '{}'\necho 'HBC bytecode version: 96'\n",
                marker.display()
            ),
        )
        .expect("compiler script");
        let mut permissions = fs::metadata(&compiler).expect("metadata").permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&compiler, permissions).expect("executable compiler");
        let engine_digest = digest_file(&root.join("lib/libhermesvm_a.a")).expect("digest");
        write_v2_receipt(
            root,
            "aarch64-apple-darwin",
            "lib/libhermesvm_a.a",
            &engine_digest,
            &format!("sha256-{}", "0".repeat(64)),
            96,
        );
        let layout = install_layout(
            root.to_path_buf(),
            "aarch64-apple-darwin",
            InstallOrigin::Bundle,
        );

        let error = validate_compiler_bundle(&layout, &compiler)
            .expect_err("unauthenticated compiler must fail");
        assert!(error.contains("refusing to execute"), "{error}");
        assert!(
            !marker.exists(),
            "hermesc ran before its digest was authenticated"
        );
    }

    #[test]
    fn receipt_requires_the_selected_engine_archive() {
        let temporary = tempfile::tempdir().expect("temporary directory");
        let root = temporary.path();
        fs::create_dir_all(root.join("lib")).expect("lib directory");
        fs::create_dir_all(root.join("bin")).expect("bin directory");
        fs::write(root.join("lib/libhermesvm_a.a"), b"selected").expect("selected archive");
        fs::create_dir(root.join("decoy")).expect("decoy directory");
        fs::write(root.join("decoy/libhermesvm_a.a"), b"decoy").expect("decoy archive");
        fs::write(root.join("bin/hermesc"), b"compiler").expect("compiler");
        let engine_digest = digest_file(&root.join("lib/libhermesvm_a.a")).expect("digest");
        write_v2_receipt(
            root,
            "aarch64-apple-darwin",
            "decoy/libhermesvm_a.a",
            &engine_digest,
            &digest_file(&root.join("bin/hermesc")).expect("compiler digest"),
            96,
        );
        let layout = install_layout(
            root.to_path_buf(),
            "aarch64-apple-darwin",
            InstallOrigin::Bundle,
        );

        let error = validate_receipt(
            &layout,
            &root.join("bin/hermesc"),
            true,
            &engine_digest,
            "96",
        )
        .expect_err("decoy archive must fail");
        assert!(error.contains("selected"), "{error}");
    }

    #[cfg(unix)]
    #[test]
    fn cross_bundle_pairing_uses_the_host_compiler_receipt_and_hbc_version() {
        use std::os::unix::fs::PermissionsExt;

        fn bundle(root: &Path, compiler: &[u8], version: u64) -> (InstallLayout, PathBuf) {
            fs::create_dir_all(root.join("include")).expect("include directory");
            fs::create_dir_all(root.join("lib")).expect("library directory");
            fs::create_dir_all(root.join("bin")).expect("compiler directory");
            fs::write(
                root.join("lib/libhermesvm_a.a"),
                root.as_os_str().as_encoded_bytes(),
            )
            .expect("engine archive");
            let compiler_path = root.join("bin/hermesc");
            fs::write(&compiler_path, compiler).expect("compiler");
            let mut permissions = fs::metadata(&compiler_path)
                .expect("metadata")
                .permissions();
            permissions.set_mode(0o755);
            fs::set_permissions(&compiler_path, permissions).expect("executable compiler");
            let engine_digest =
                digest_file(&root.join("lib/libhermesvm_a.a")).expect("engine digest");
            let compiler_digest = digest_file(&compiler_path).expect("compiler digest");
            write_v2_receipt(
                root,
                "aarch64-apple-darwin",
                "lib/libhermesvm_a.a",
                &engine_digest,
                &compiler_digest,
                version,
            );
            (
                install_layout(
                    root.to_path_buf(),
                    "aarch64-apple-darwin",
                    InstallOrigin::Bundle,
                ),
                compiler_path,
            )
        }

        let temporary = tempfile::tempdir().expect("temporary directory");
        let target_script = b"#!/bin/sh\necho 'HBC bytecode version: 96'\n# target compiler\n";
        let host_script =
            b"#!/bin/sh\necho 'HBC bytecode version: 96'\n# different host compiler\n";
        let (target, _) = bundle(&temporary.path().join("target"), target_script, 96);
        let (host, host_compiler) = bundle(&temporary.path().join("host"), host_script, 96);

        let host_version = validate_compiler_bundle(&host, &host_compiler)
            .expect("host compiler is authenticated by the host receipt");
        assert_ne!(
            digest_file(&temporary.path().join("target/bin/hermesc")).unwrap(),
            digest_file(&host_compiler).unwrap(),
            "fixture compiler digests must differ"
        );
        let target_engine_digest = digest_file(&target.vm_archive).expect("target engine digest");
        validate_receipt(
            &target,
            &host_compiler,
            false,
            &target_engine_digest,
            &host_version,
        )
        .expect("matching HBC versions permit a cross-bundle pairing");

        let mut mismatched: serde_json::Value = serde_json::from_slice(
            &fs::read(target.root.join("hermes-input-receipt.json")).expect("target receipt"),
        )
        .expect("target receipt JSON");
        mismatched["bytecode"]["version"] = serde_json::Value::from(97);
        fs::write(
            target.root.join("hermes-input-receipt.json"),
            serde_json::to_vec_pretty(&mismatched).expect("mismatched receipt JSON"),
        )
        .expect("mismatched target receipt");
        let error = validate_receipt(
            &target,
            &host_compiler,
            false,
            &target_engine_digest,
            &host_version,
        )
        .expect_err("different HBC versions must fail");
        assert!(error.contains("HBC bytecode version"), "{error}");
    }

    #[test]
    fn a_missing_lean_archive_fails_only_when_lean_is_requested() {
        let temporary = tempfile::tempdir().expect("temporary directory");
        let root = temporary.path();
        fs::create_dir_all(root.join("include")).expect("include directory");
        fs::create_dir_all(root.join("lib")).expect("lib directory");
        fs::write(root.join("lib/libhermesvm_a.a"), b"full").expect("full archive");
        let layout = install_layout(
            root.to_path_buf(),
            "aarch64-apple-darwin",
            InstallOrigin::Override,
        );

        validate_layout(&layout, false).expect("full selection accepts the old local layout");
        let error = validate_layout(&layout, true).expect_err("lean selection needs lean bytes");
        assert!(error.contains("lean Hermes VM archive"), "{error}");
        assert!(error.contains("containing the lean archive"), "{error}");
    }

    #[test]
    fn every_present_lean_archive_is_bound_by_the_receipt_archive_manifest() {
        let temporary = tempfile::tempdir().expect("temporary directory");
        let root = temporary.path();
        fs::create_dir_all(root.join("include")).expect("include directory");
        fs::create_dir_all(root.join("lib")).expect("lib directory");
        fs::create_dir_all(root.join("bin")).expect("bin directory");
        fs::write(root.join("lib/libhermesvm_a.a"), b"full").expect("full archive");
        fs::write(root.join("lib/libhermesvmlean_a.a"), b"lean").expect("lean archive");
        fs::write(root.join("bin/hermesc"), b"compiler").expect("compiler");
        let full_digest = digest_file(&root.join("lib/libhermesvm_a.a")).expect("full digest");
        let lean_digest = digest_file(&root.join("lib/libhermesvmlean_a.a")).expect("lean digest");
        let compiler_digest = digest_file(&root.join("bin/hermesc")).expect("compiler digest");
        write_v2_receipt(
            root,
            "aarch64-apple-darwin",
            "lib/libhermesvm_a.a",
            &full_digest,
            &compiler_digest,
            96,
        );
        let layout = install_layout(
            root.to_path_buf(),
            "aarch64-apple-darwin",
            InstallOrigin::Bundle,
        );
        let error = validate_receipt(&layout, &root.join("bin/hermesc"), true, &full_digest, "96")
            .expect_err("a present lean archive must be bound even without link-lean");
        assert!(error.contains("does not bind"), "{error}");

        let receipt_path = root.join("hermes-input-receipt.json");
        let mut receipt: serde_json::Value =
            serde_json::from_slice(&fs::read(&receipt_path).expect("receipt")).expect("JSON");
        receipt["archives"] = serde_json::json!([
            { "path": "lib/libhermesvm_a.a", "digest": full_digest },
            { "path": "lib/libhermesvmlean_a.a", "digest": lean_digest }
        ]);
        fs::write(
            &receipt_path,
            serde_json::to_vec_pretty(&receipt).expect("receipt JSON"),
        )
        .expect("receipt");
        validate_receipt(&layout, &root.join("bin/hermesc"), true, &full_digest, "96")
            .expect("manifest authenticates the selected lean archive");

        receipt["archives"][1]["digest"] =
            serde_json::Value::String(format!("sha256-{}", "0".repeat(64)));
        fs::write(
            &receipt_path,
            serde_json::to_vec_pretty(&receipt).expect("receipt JSON"),
        )
        .expect("receipt");
        let error = validate_receipt(&layout, &root.join("bin/hermesc"), true, &full_digest, "96")
            .expect_err("changed lean identity must fail");
        assert!(error.contains("LEAN_ENGINE_DIGEST"), "{error}");
    }
}
