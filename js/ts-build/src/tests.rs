use super::*;

#[test]
fn seeded_tools_resolve_relative_paths_before_running_in_the_snapshot() {
    let cwd = env::current_dir().unwrap();
    let tools = tempfile::tempdir_in(&cwd).unwrap();
    for name in ["bin/esbuild", "lib/tsc"] {
        let path = tools
            .path()
            .join(name)
            .with_extension(env::consts::EXE_EXTENSION);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"fixture").unwrap();
    }
    let paths = Tools::resolve_in(tools.path().strip_prefix(&cwd).unwrap()).unwrap();
    assert_eq!(
        paths.bundler,
        tools
            .path()
            .join("bin/esbuild")
            .with_extension(env::consts::EXE_EXTENSION)
            .canonicalize()
            .unwrap()
    );
    assert_eq!(
        paths.checker,
        tools
            .path()
            .join("lib/tsc")
            .with_extension(env::consts::EXE_EXTENSION)
            .canonicalize()
            .unwrap()
    );
}

#[test]
fn define_args_are_mode_specific_sorted_json_literals() {
    let env = PublicEnv::try_from_pairs([("Z_LAST", "tail"), ("A_FIRST", "quote\"\n\\")]).unwrap();
    assert_eq!(env.keys().collect::<Vec<_>>(), ["A_FIRST", "Z_LAST"]);
    for (mode, name) in [
        (BuildMode::Release, "production"),
        (
            BuildMode::Development {
                skip_typecheck: false,
            },
            "development",
        ),
        (
            BuildMode::Development {
                skip_typecheck: true,
            },
            "development",
        ),
    ] {
        let expected = format!("--define:process.env.NODE_ENV=\"{name}\"");
        assert_eq!(define_args(mode, &PublicEnv::default()), [expected.clone()]);
        assert_eq!(
            define_args(mode, &env),
            [
                expected,
                r#"--define:process.env.A_FIRST="quote\"\n\\""#.into(),
                r#"--define:process.env.Z_LAST="tail""#.into(),
            ]
        );
    }
}

#[test]
fn public_env_bounds_and_replacement_are_atomic() {
    let mut env = PublicEnv::new();
    let key = format!("_{}", "a".repeat(127));
    env.insert(&key, "é".repeat(2048)).unwrap();
    assert!(env.insert(&key, "é".repeat(2049)).is_err());
    assert_eq!(
        define_args(BuildMode::Release, &env)[1],
        format!(
            "--define:process.env.{key}={}",
            serde_json::to_string(&"é".repeat(2048)).unwrap()
        )
    );
    env.insert(&key, "replacement").unwrap();
    assert_eq!(env.keys().count(), 1);
    assert!(PublicEnv::try_from_pairs([("GOOD", "ok"), ("NODE_ENV", "bad")]).is_err());
}

#[test]
fn compile_to_ibc_emits_verified_ibex_bytecode_for_admitted_bundle() {
    let source = "function add(a, b) {\n  return a + b;\n}\nexport { add };\n";
    let (bundle_mjs, uses_intl, counts) = admit::admit_and_format(
        source,
        r#"{"version":3,"sources":["app.ts"],"mappings":"AAAA"}"#,
        &["app.ts"],
        GrantedCapabilities::default(),
    )
    .unwrap();
    let export_range = bundle_mjs.export().map(|c| c.range.clone());
    let manifest = BundleManifest {
        format_version: 1,
        ecmascript_edition: TARGET_ECMASCRIPT_EDITION.into(),
        exports: vec!["add".into()],
        export_range,
        modules: vec![],
        uses_intl,
        defined_env: vec![],
        bundle_sha256: sha256_hex(bundle_mjs.as_bytes()),
        tools: ToolDigests {
            bundler: ToolDigest {
                name: "esbuild".into(),
                version: "0.0.0".into(),
                sha256: String::new(),
            },
            checker: None,
        },
    };
    let built = BuiltBundle {
        bundle_mjs,
        manifest,
        manifest_json: "{}".into(),
        counts,
    };
    let ibc = compile_to_ibc(&built).expect("compile admitted bundle to .ibc");
    assert!(ibc.starts_with(b"IBC0"), "expected IBC0 magic header");
}
