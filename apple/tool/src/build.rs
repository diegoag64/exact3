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
    let app = if reference { "reference" } else { "hello" };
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
    let mut sources = vec![root().join("apple/swift/App.swift")];
    if reference {
        sources.push(root().join("apple/swift/Reference.swift"));
    } else {
        let (plan, map) = contract::compile_path_mapped(&root().join("apps/hello/app.contract"))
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
        fs::write(bundle.join("hello.plan"), plan.encode()).map_err(|e| e.to_string())?;
        fs::write(out.join("Scene.h"), exact_scene::C_HEADER).map_err(|e| e.to_string())?;
        fs::write(out.join("Scene.swift"), exact_scene::SWIFT).map_err(|e| e.to_string())?;
        sources.extend([
            out.join("Scene.swift"),
            root().join("apple/swift/Applier.swift"),
        ]);
        if development {
            let mut origins = String::from("// Generated from the compiler source map.\nimport Foundation\nfunc sourceOrigin(_ encodedSite: UInt32) -> Any {\nswitch encodedSite {\n");
            for site in 0..plan.nodes.len() {
                if let Some((file, span)) = map.node(site) {
                    let public = file
                        .strip_prefix(root())
                        .map_err(|_| "source map escapes the app tree")?;
                    let source = fs::read_to_string(file).map_err(|e| e.to_string())?;
                    let line_start = source
                        .split_inclusive('\n')
                        .take(span.line as usize - 1)
                        .map(str::len)
                        .sum::<usize>();
                    let line = source[line_start..]
                        .split('\n')
                        .next()
                        .ok_or("missing mapped line")?;
                    let offset = |col: u32| {
                        line.char_indices()
                            .nth(col as usize - 1)
                            .map_or(line.len(), |(i, _)| i)
                    };
                    // The compiler maps the tag. M0's single-line declaration ends at the line's end.
                    // M1 needs complete expression ranges directly from the compiler's source map.
                    let value = serde_json::json!({"file": public.to_string_lossy(), "line": span.line,
                        "column": span.col, "tagEndColumn": span.end_col,
                        "endColumn": line.trim_end().chars().count() + 1,
                        "start": line_start + offset(span.col), "end": line_start + line.trim_end().len()});
                    let json = serde_json::to_string(&value).map_err(|e| e.to_string())?;
                    let literal = serde_json::to_string(&json).map_err(|e| e.to_string())?;
                    origins.push_str(&format!("case {}: return try! JSONSerialization.jsonObject(with: Data({literal}.utf8))\n", site + 1));
                }
            }
            origins.push_str("default: return NSNull()\n}\n}\n");
            fs::write(out.join("SourceOrigins.swift"), origins).map_err(|e| e.to_string())?;
            sources.push(out.join("SourceOrigins.swift"));
        }
    }
    let bridge = if reference {
        "#include \"Clock.h\"\n"
    } else {
        "#include \"Session.h\"\n#include \"Clock.h\"\n"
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
    if !development
        && !reference
        && (holds("apps/hello/app.contract") || symbols.contains("sourceOrigin"))
    {
        return Err(Failure::finding(
            "release provenance is linked; omit the development source table",
            &[
                "cargo",
                "run",
                "-p",
                "exact-apple-tool",
                "--",
                "build",
                "device",
            ],
        ));
    }
    // The self-open is a development instrument and the event log a simulator one. Each marker
    // must be in the build that has the instrument, so that its absence elsewhere is evidence.
    // UIKit's protocol metadata names sceneDidBecomeActive in every build, so the handler is
    // looked for among the symbols; Swift keeps strings of up to 15 bytes in code, so the
    // markers are longer strings and the property's metadata name.
    let markers = [
        ("--open-own-url", holds("--open-own-url"), development),
        ("ownURL", holds("ownURL"), development),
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
