use crate::{artifact, ledger, root, run, sdk_tool, strings, Failure, Result};
use exact_op::Outcome;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub simulator: bool,
    pub development: bool,
    pub reference: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Product {
    pub bundle: PathBuf,
    pub executable: PathBuf,
    pub identifier: String,
    pub executable_bytes: u64,
    pub bundle_bytes: u64,
    pub ledger: BTreeMap<String, u64>,
}

pub fn prebuild(simulator: bool) -> Result<()> {
    let target = if simulator {
        "aarch64-apple-ios-sim"
    } else {
        "aarch64-apple-ios"
    };
    let mut args = strings(&[
        "rustc",
        "--locked",
        "-p",
        "exact-apple-session",
        "--release",
        "--lib",
        "--target",
        target,
        "--crate-type",
        "staticlib",
        "--target-dir",
        "target/skelios/rust",
        "--config",
        "profile.release.lto=\"fat\"",
        "--config",
        "profile.release.opt-level=\"z\"",
        "--config",
        "profile.release.strip=false",
    ]);
    for package in ["exact-kernel", "exact-runner", "taffy"] {
        args.extend([
            "--config".into(),
            format!("profile.release.package.{package}.opt-level=3"),
        ]);
    }
    run("cargo", &args)?;
    Ok(())
}

/// The archive is prebuilt separately. This operation runs only the compiler and SDK tools.
pub fn build(options: Options) -> Result<Product> {
    build_app(options, "hello")
}

pub fn build_app(options: Options, app: &str) -> Result<Product> {
    let Options {
        simulator,
        development,
        reference,
    } = options;
    let platform = if simulator { "simulator" } else { "device" };
    let flavor = if development {
        "development"
    } else {
        "release"
    };
    let app = if reference { "reference" } else { app };
    let out = root().join(format!("target/skelios/{platform}-{app}-{flavor}"));
    fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let bundle = out.join("Hello.app");
    fs::create_dir_all(&bundle).map_err(|e| e.to_string())?;
    let sdk_name = if simulator {
        "iphonesimulator"
    } else {
        "iphoneos"
    };
    let sdk = sdk_tool("xcrun", &strings(&["--sdk", sdk_name, "--show-sdk-path"]))?;
    let triple = if simulator {
        "arm64-apple-ios16.0-simulator"
    } else {
        "arm64-apple-ios16.0"
    };
    let identifier = format!("org.exact.skeleton.{app}.{flavor}");
    let executable = bundle.join("Hello");
    let mut navigation = false;
    let mut appearance = false;
    let mut heading = false;
    let mut sources = vec![root().join("apple/swift/App.swift")];
    if reference {
        sources.push(root().join("apple/swift/Reference.swift"));
    } else {
        let (plan, map) =
            contract::compile_path_mapped(&root().join(format!("apps/{app}/app.contract")))
                .map_err(|e| {
                    Failure::finding(
                        format!("hello compilation refused: {e:?}"),
                        &[
                            "cargo",
                            "run",
                            "-p",
                            "exact-apple-tool",
                            "--",
                            "build",
                            "simulator",
                            "development",
                        ],
                    )
                })?;
        let bytes = plan.encode();
        let (header, registry) = crate::selection::swift(&bytes)?;
        navigation = header.contains("exact_links_router(");
        appearance = crate::selection::appearance(&plan);
        heading = navigation || crate::selection::heading(&plan);
        let registry = if appearance { registry } else { registry + "extension SessionView { func style(_ id: UInt32) {} ; func refreshAppearance() {} ; func mountOrder(_ roots: [UInt32]) -> [UInt32] { snapshot?.subtree(roots) ?? [] } }\n" };
        if appearance { sources.push(root().join("apple/swift/Style.swift")); }
        let registry = if heading { registry } else { registry + "extension SessionView { func headingFont(_ id: UInt32) -> UIFont? { nil } }\n" };
        if heading { sources.push(root().join("apple/swift/Heading.swift")); }
        fs::write(out.join("Links.h"), header).map_err(|e| e.to_string())?;
        fs::write(out.join("Links.swift"), registry).map_err(|e| e.to_string())?;
        sources.push(out.join("Links.swift"));
        if development {
            fs::write(
                bundle.join("hello.sites"),
                map.development_table(&bytes, &root())?,
            )
            .map_err(|e| e.to_string())?;
        }
        fs::write(bundle.join("hello.plan"), bytes).map_err(|e| e.to_string())?;
        if app == "notes" {
            let table: toml::Value =
                toml::from_str(include_str!("../../fixtures.toml")).map_err(|e| e.to_string())?;
            let mut rows = serde_json::to_value(&table["reply"]).map_err(|e| e.to_string())?;
            for row in rows.as_array_mut().ok_or("fixture replies must be rows")? {
                let body = row["body"].as_str().ok_or("fixture needs a body path")?;
                row["body"] =
                    serde_json::json!(fs::read_to_string(root().join("apps/notes").join(body))
                        .map_err(|e| e.to_string())?);
            }
            fs::write(bundle.join("fixtures.json"), rows.to_string()).map_err(|e| e.to_string())?;
        }
        fs::write(out.join("Scene.h"), exact_scene::C_HEADER).map_err(|e| e.to_string())?;
        fs::write(out.join("Scene.swift"), exact_scene::SWIFT).map_err(|e| e.to_string())?;
        sources.extend([
            out.join("Scene.swift"),
            root().join("apple/swift/Applier.swift"),
            root().join("apple/swift/Snapshot.swift"),
        ]);
        if navigation {
            sources.push(root().join("apple/swift/Navigation.swift"));
        }
        if development && app == "notes" {
            sources.push(root().join("apple/tests/swift/Notes.swift"));
            sources.push(root().join("apple/tests/swift/Comparison.swift"));
            sources.push(root().join("apple/tests/swift/Fixtures.swift"));
            sources.push(root().join("apple/tests/swift/Drawing.swift"));
            sources.push(root().join("apple/tests/swift/SceneChecks.swift"));
            sources.push(root().join("apple/tests/swift/Timing.swift"));
            sources.push(root().join("apple/tests/swift/Back.swift"));
        }
    }
    let bridge = if reference {
        "#include \"Clock.h\"\n"
    } else {
        "#include \"Session.h\"\n#include \"Links.h\"\n#include \"Clock.h\"\n"
    };
    fs::write(out.join("Bridge.h"), bridge).map_err(|e| e.to_string())?;
    let mut args = strings(&[
        "--sdk",
        sdk_name,
        "swiftc",
        "-parse-as-library",
        "-Osize",
        "-whole-module-optimization",
        "-swift-version",
        "5",
        "-module-name",
        "ExactHello",
        "-sdk",
        &sdk,
        "-target",
        triple,
        "-import-objc-header",
    ]);
    args.push(out.join("Bridge.h").display().to_string());
    args.extend([
        "-I".into(),
        out.display().to_string(),
        "-I".into(),
        root().join("apple/include").display().to_string(),
        "-module-cache-path".into(),
        root()
            .join("target/skelios/swift-cache")
            .display()
            .to_string(),
    ]);
    if !development {
        args.extend(strings(&[
            "-Xfrontend",
            "-disable-reflection-metadata",
            "-Xlinker",
            "-no_function_starts",
        ]));
    }
    if heading { args.extend(strings(&["-D", "HEADING"])); }
    if appearance { args.extend(strings(&["-D", "APPEARANCE"])); }
    if navigation {
        args.extend(strings(&["-D", "NAVIGATION"]));
    }
    if app == "notes" {
        args.extend(strings(&["-D", "NOTES"]));
    }
    if development {
        args.extend(strings(&["-D", "DEVELOPMENT"]));
    }
    if simulator {
        sources.push(root().join("apple/swift/Observation.swift"));
        if !reference {
            sources.push(root().join("apple/swift/AppliedTree.swift"));
        }
        args.extend(strings(&["-D", "OBSERVATION"]));
        run(
            "xcrun",
            &[
                strings(&[
                    "--sdk",
                    sdk_name,
                    "clang",
                    "-target",
                    triple,
                    "-isysroot",
                    &sdk,
                    "-Oz",
                    "-c",
                ]),
                vec![
                    root().join("apple/swift/Clock.c").display().to_string(),
                    "-I".into(),
                    root().join("apple/include").display().to_string(),
                    "-o".into(),
                    out.join("Clock.o").display().to_string(),
                ],
            ]
            .concat(),
        )?;
        args.push(out.join("Clock.o").display().to_string());
    }
    args.extend(sources.iter().map(|p| p.display().to_string()));
    if !reference {
        let target = if simulator {
            "aarch64-apple-ios-sim"
        } else {
            "aarch64-apple-ios"
        };
        let archive = root().join(format!(
            "target/skelios/rust/{target}/release/libexact_apple_session.a"
        ));
        if !archive.is_file() {
            return Err(Failure::environment(format!(
                "missing archive for {target}; run exact-apple-tool prebuild {platform}"
            )));
        }
        args.push(archive.display().to_string());
    }
    args.extend(strings(&[
        "-framework",
        "UIKit",
        "-framework",
        "QuartzCore",
        "-framework",
        "Security",
        "-liconv",
        "-Xlinker",
        "-dead_strip",
        "-Xlinker",
        "-no_adhoc_codesign",
        "-Xlinker",
        "-map",
        "-Xlinker",
    ]));
    args.push(out.join("link.map").display().to_string());
    if !simulator {
        args.extend(strings(&["-Xlinker", "-no_uuid"]));
    }
    args.extend(["-o".into(), executable.display().to_string()]);
    run("xcrun", &args)?;
    let symbols = run("xcrun", &["nm".into(), executable.display().to_string()])?;
    fs::write(out.join("symbols.txt"), &symbols).map_err(|e| e.to_string())?;
    let binary = fs::read(&executable).map_err(|e| e.to_string())?;
    let holds = |text: &str| binary.windows(text.len()).any(|w| w == text.as_bytes());
    // The self-open is a development instrument and the event log a simulator one. Each marker
    // must be in the build that has the instrument, so that its absence elsewhere is evidence.
    // UIKit's protocol metadata names sceneDidBecomeActive in every build, so the handler is
    // looked for among the symbols; Swift keeps strings of up to 15 bytes in code, so the
    // markers are longer strings and the property's metadata name.
    let markers = [
        ("--open-own-url", holds("--open-own-url"), development),
        ("ownURL", holds("ownURL"), development),
        (
            "exact_session_development_sites",
            symbols.contains("exact_session_development_sites"),
            development && !reference,
        ),
        (
            "accessibility automation entry unavailable",
            holds("accessibility automation entry unavailable"),
            development && app == "notes",
        ),
        (
            "revisionWork",
            !reference && symbols.contains("revisionWork"),
            development && !reference,
        ),
        (
            "sceneDidBecomeActive",
            symbols.contains("sceneDidBecomeActive"),
            development,
        ),
        ("org.exact.skeleton", holds("org.exact.skeleton"), simulator),
    ];
    if let Some((marker, found, _)) = markers.iter().find(|(_, found, want)| found != want) {
        let message = if *found {
            format!("the {flavor} {platform} executable holds {marker:?}; compile the self-open under DEVELOPMENT and the event log under OBSERVATION only")
        } else {
            format!("the {flavor} {platform} executable lacks {marker:?}, so its absence elsewhere proves nothing; name a marker the instrument links")
        };
        return Err(Failure::finding(
            message,
            &[
                "cargo",
                "run",
                "-p",
                "exact-apple-tool",
                "--",
                "build",
                platform,
            ],
        ));
    }
    run("xcrun", &["strip".into(), executable.display().to_string()])?;
    fs::write(bundle.join("Info.plist"), plist(&identifier)).map_err(|e| e.to_string())?;
    if simulator {
        run(
            "/usr/bin/codesign",
            &[
                "--force".into(),
                "--sign".into(),
                "-".into(),
                bundle.display().to_string(),
            ],
        )?;
    }
    let executable_bytes = fs::metadata(&executable).map_err(|e| e.to_string())?.len();
    let ledger = ledger::of_bundle(&out.join("link.map"), &bundle, &executable)?;
    let bundle_bytes = directory_bytes(&bundle)?;
    if ledger.values().sum::<u64>() != bundle_bytes {
        return Err(Failure::Internal(format!(
            "the ledger attributes {} of the bundle's {bundle_bytes} bytes",
            ledger.values().sum::<u64>()
        )));
    }
    let product = Product {
        bundle_bytes,
        bundle,
        executable,
        identifier,
        executable_bytes,
        ledger,
    };
    fs::write(
        out.join("product.json"),
        serde_json::to_vec_pretty(&product).unwrap(),
    )
    .map_err(|e| e.to_string())?;
    Ok(product)
}

pub fn outcome(product: &Product) -> Result<Outcome> {
    let mut outcome = Outcome::new(
        serde_json::to_value(product).unwrap(),
        "The Apple bundle is linked.",
    );
    for path in [
        product.executable.clone(),
        product.bundle.join("Info.plist"),
        product.bundle.parent().unwrap().join("link.map"),
    ] {
        outcome.artifacts.push(artifact(&path)?);
    }
    let plan = product.bundle.join("hello.plan");
    if plan.exists() {
        outcome.artifacts.push(artifact(&plan)?);
    }
    Ok(outcome)
}

fn directory_bytes(path: &Path) -> Result<u64> {
    let mut bytes = 0;
    for entry in fs::read_dir(path).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        bytes += if entry.path().is_dir() {
            directory_bytes(&entry.path())?
        } else {
            entry.metadata().map_err(|e| e.to_string())?.len()
        };
    }
    Ok(bytes)
}

fn plist(identifier: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>{identifier}</string>
<key>CFBundleExecutable</key><string>Hello</string>
<key>CFBundleName</key><string>Hello</string><key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleVersion</key><string>1</string><key>CFBundleShortVersionString</key><string>1.0</string>
<key>MinimumOSVersion</key><string>16.0</string><key>UIDeviceFamily</key><array><integer>1</integer><integer>2</integer></array>
<key>UILaunchScreen</key><dict/><key>UIStatusBarHidden</key><true/><key>UIViewControllerBasedStatusBarAppearance</key><false/>
<key>CFBundleURLTypes</key><array><dict><key>CFBundleURLSchemes</key><array><string>exact3</string></array></dict></array>
<key>UIApplicationSceneManifest</key><dict><key>UIApplicationSupportsMultipleScenes</key><false/>
<key>UISceneConfigurations</key><dict><key>UIWindowSceneSessionRoleApplication</key><array><dict>
<key>UISceneConfigurationName</key><string>Exact</string><key>UISceneClassName</key><string>UIWindowScene</string>
<key>UISceneDelegateClassName</key><string>ExactHello.SceneDelegate</string></dict></array></dict></dict>
</dict></plist>
"#
    )
}
