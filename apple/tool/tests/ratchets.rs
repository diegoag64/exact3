#[path = "../../../tools/browser/cargo.rs"]
mod tools;
use exact_apple_tool::{
    build::{self, Options},
    ratchets, root, Result,
};

#[test]
fn device_byte_acceptance_refuses_one_extra_byte() -> Result<()> {
    let limits: toml::Value = toml::from_str(include_str!("../../ratchets.toml")).unwrap();
    let ledgers: std::collections::BTreeMap<String, exact_apple_tool::ledger::Ledger> =
        toml::from_str(include_str!("../../ledger.toml")).unwrap();
    let mut evidence = serde_json::json!({});
    for name in ["hello", "reference", "notes"] {
        let (executable, bundle) = if name == "notes" {
            (
                exact_apple_tool::ledger::executable_bytes(&ledgers[name]),
                ledgers[name].values().sum(),
            )
        } else {
            (
                limits["device"][name]["executable_bytes"]
                    .as_integer()
                    .unwrap() as u64,
                limits["device"][name]["bundle_bytes"].as_integer().unwrap() as u64,
            )
        };
        let mut ledger = ledgers[name].clone();
        let residual = exact_apple_tool::ledger::UNOWNED;
        let code = exact_apple_tool::ledger::executable_bytes(&ledger) - ledger[residual];
        ledger.insert(residual.into(), executable.checked_sub(code).unwrap());
        ledger.retain(|key, _| !key.starts_with("resource:"));
        ledger.insert("resource:fixture".into(), bundle - executable);
        evidence[name] = serde_json::json!({
            "executable_bytes": executable,
            "bundle_bytes": bundle,
            "ledger": ledger,
        });
    }
    ratchets::check(&mut evidence)?;
    for app in ["hello", "notes"] {
        for (group, &size) in &ledgers[app] {
            if group == exact_apple_tool::ledger::UNOWNED || group.starts_with("resource:") {
                continue;
            }
            let mut seed = evidence.clone();
            seed[app]["ledger"][group] = (size + 1).into();
            let residual = &mut seed[app]["ledger"][exact_apple_tool::ledger::UNOWNED];
            *residual = (residual.as_u64().unwrap() - 1).into();
            let error = ratchets::check(&mut seed).unwrap_err().to_string();
            assert!(error.contains(&format!(
                "{app} {group}: recorded {size}, measured {}, difference +1 bytes exceeds its code ceiling",
                size + 1
            )), "{error}");
        }
        for field in ["executable_bytes", "bundle_bytes"] {
            let mut seed = evidence.clone();
            seed[app][field] = (seed[app][field].as_u64().unwrap() + 1).into();
            let resource = seed[app]["ledger"]["resource:fixture"].as_u64().unwrap();
            let resource = if field == "executable_bytes" {
                let residual = &mut seed[app]["ledger"][exact_apple_tool::ledger::UNOWNED];
                *residual = (residual.as_u64().unwrap() + 1).into();
                resource - 1
            } else {
                resource + 1
            };
            seed[app]["ledger"]["resource:fixture"] = resource.into();
            let error = ratchets::check(&mut seed).unwrap_err().to_string();
            assert!(error.contains(&format!("device.{app}.{field}")), "{error}");
            assert!(
                error.contains("difference +1 bytes exceeds its ceiling"),
                "{error}"
            );
        }
    }
    Ok(())
}

#[test]
#[ignore = "links the current device products and checks their measured bytes"]
fn current_device_products_stay_within_their_ceilings() -> Result<()> {
    let mut evidence = serde_json::json!({});
    for (name, reference) in [("hello", false), ("reference", true)] {
        let product = build::build(Options {
            reference,
            simulator: false,
            development: false,
        })?;
        evidence[name] = serde_json::to_value(product).unwrap();
    }
    for (name, app) in [
        ("notes", "notes"),
        ("images", "apple-images"),
        ("list", "apple-list"),
        ("navigation", "apple-navigation"),
    ] {
        evidence[name] = serde_json::to_value(build::build_app(
            Options {
                reference: false,
                simulator: false,
                development: false,
            },
            app,
        )?)
        .unwrap();
    }
    let records: serde_json::Value =
        serde_json::from_str(include_str!("images/main-products.json"))
            .map_err(|error| error.to_string())?;
    let control = device_control()?;
    let mut main_ledgers = std::collections::BTreeMap::new();
    let mut failures = Vec::new();
    let recorded: std::collections::BTreeMap<String, exact_apple_tool::ledger::Ledger> =
        toml::from_str(include_str!("../../ledger.toml")).unwrap();
    for app in ["hello", "notes", "images", "list", "navigation"] {
        let product: build::Product = serde_json::from_value(evidence[app].clone()).unwrap();
        let swift = product.ledger.get("swift:ExactHello").copied().unwrap_or(0);
        let comparison = recorded
            .get(app)
            .and_then(|ledger| ledger.get("swift:ExactHello"))
            .map(|&was| {
                format!(
                    ", recorded {was}, difference {:+} bytes",
                    swift as i64 - was as i64
                )
            })
            .unwrap_or_default();
        eprintln!(
            "{app}: executable {} bytes, bundle {} bytes, Swift {swift} bytes{comparison}",
            product.executable_bytes, product.bundle_bytes
        );
        match compare_recorded_product(app, &product, &records[app], control.as_ref()) {
            Ok(Some(ledger)) => {
                main_ledgers.insert(app.to_string(), ledger);
            }
            Ok(None) => {}
            Err(error) => failures.push(error.to_string()),
        }
    }
    if let Err(error) = unchanged_native_tab_bundle() {
        failures.push(error.to_string());
    }
    if let Err(error) = ratchets::check_against(&mut evidence, &main_ledgers) {
        failures.push(error.to_string());
    }
    std::fs::create_dir_all(root().join("target/lane")).map_err(|e| e.to_string())?;
    std::fs::write(
        root().join("target/lane/device-ratchets.json"),
        serde_json::to_vec_pretty(&evidence).unwrap(),
    )
    .map_err(|e| e.to_string())?;
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n").into())
    }
}

fn check_navigation_text(ceiling: u64, after: u64) -> Result<()> {
    if after > ceiling {
        return Err(format!(
            "navigation linked text exceeds its recorded ceiling of {ceiling} bytes by {}",
            after - ceiling
        )
        .into());
    }
    Ok(())
}

#[test]
fn device_navigation_check_refuses_one_byte_over_its_allowance() {
    check_navigation_text(8192, 8191).unwrap();
    check_navigation_text(8192, 8192).unwrap();
    let error = check_navigation_text(8192, 8193).unwrap_err();
    assert!(error.to_string().contains("ceiling of 8192 bytes by 1"));
}

fn unchanged_native_tab_bundle() -> Result<()> {
    use std::{collections::BTreeMap, fs, path::Path};
    let Some(path) = std::env::var_os("EXACT_IMAGE_MAIN_PRODUCTS") else {
        return Ok(());
    };
    let control: serde_json::Value =
        serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    let Some(control) = control["scene-tabs-control"]["bundle"].as_str() else {
        return Ok(());
    };
    let source = root().join("target/ascene1/two-tabs");
    fs::create_dir_all(&source).map_err(|e| e.to_string())?;
    fs::write(
        source.join("app.json"),
        include_str!("scene_admission/app.json"),
    )
    .map_err(|e| e.to_string())?;
    let contract = source.join("app.contract");
    fs::write(&contract, include_str!("scene_admission/two-tabs.contract"))
        .map_err(|e| e.to_string())?;
    let product = build::build_app_from(
        Options {
            simulator: false,
            development: false,
            reference: false,
        },
        "scene-tabs-control",
        &contract,
    )?;
    fn files(
        root: &Path,
        dir: &Path,
        result: &mut BTreeMap<std::path::PathBuf, Vec<u8>>,
    ) -> std::io::Result<()> {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            if entry.file_type()?.is_dir() {
                files(root, &path, result)?;
            } else {
                result.insert(path.strip_prefix(root).unwrap().to_owned(), fs::read(path)?);
            }
        }
        Ok(())
    }
    let control = Path::new(control);
    let (mut main, mut lane) = (BTreeMap::new(), BTreeMap::new());
    files(control, control, &mut main).map_err(|e| e.to_string())?;
    files(&product.bundle, &product.bundle, &mut lane).map_err(|e| e.to_string())?;
    let changed: std::collections::BTreeSet<_> = main
        .keys()
        .chain(lane.keys())
        .filter(|key| main.get(*key) != lane.get(*key))
        .collect();
    if !changed.is_empty() {
        return Err(format!("two-tab bundle differs from current main at {changed:?}").into());
    }
    eprintln!(
        "two-tab app: all {} bundle files are byte-identical to current main",
        lane.len()
    );
    Ok(())
}

#[test]
#[ignore = "the gate row prepares optimized host products before running this check"]
fn hello_links_no_scroll_clock_collection_or_timer() {
    catalogue::check();
    let product = tools::tool(
        &root(),
        "input-check",
        &[
            "-p",
            "exact-apple-tool",
            "--release",
            "--examples",
            "--config",
            "apple/tool/release.toml",
        ],
    );
    let output = std::process::Command::new(product).output().unwrap();
    let log = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "prepared input check failed: {log}"
    );
    assert_eq!(
        log.matches("unconditional image roots refused:").count(),
        1,
        "the prepared check must run exactly once: {log}"
    );
}

fn device_control() -> Result<Option<serde_json::Value>> {
    std::env::var_os("EXACT_IMAGE_MAIN_PRODUCTS")
        .map(std::fs::read_to_string)
        .transpose()
        .map_err(|error| error.to_string())?
        .map(|text| serde_json::from_str(&text).map_err(|error| error.to_string().into()))
        .transpose()
}

fn compare_recorded_product(
    app: &str,
    product: &build::Product,
    recorded: &serde_json::Value,
    control: Option<&serde_json::Value>,
) -> Result<Option<exact_apple_tool::ledger::Ledger>> {
    use sha2::{Digest, Sha256};
    use std::{fs, path::Path};
    let bytes = fs::read(&product.executable).map_err(|error| error.to_string())?;
    let digest = identity::digest(&bytes)?;
    let reordered = accepted_hello_reordering(app, recorded, &digest, bytes.len() as u64);
    let mut control_ledger = None;
    if let Some(baseline) = control.and_then(|products| products.get(app)) {
        let recorded_bytes = baseline["executable_bytes"]
            .as_u64()
            .ok_or_else(|| format!("{app} control needs executable_bytes"))?;
        let control_digest = baseline["content_sha256"]
            .as_str()
            .ok_or_else(|| format!("{app} control needs content_sha256"))?;
        eprintln!(
            "{app}: content sha256 {digest}, control {control_digest}; raw sha256 {:x}",
            Sha256::digest(&bytes)
        );
        let reference_path = |field| {
            baseline[field]
                .as_str()
                .map(Path::new)
                .ok_or_else(|| format!("{app} device capture needs {field}; rebuild the control"))
        };
        let executable = reference_path("executable")?;
        let link_map = reference_path("link_map")?;
        let product_map = product
            .bundle
            .parent()
            .ok_or("product has no build directory")?
            .join("link.map");
        for (reference, candidate) in [
            (executable, product.executable.as_path()),
            (link_map, product_map.as_path()),
        ] {
            let canonical = |path: &Path| {
                fs::canonicalize(path).map_err(|error| format!("read {path:?}: {error}"))
            };
            if canonical(reference)? == canonical(candidate)? {
                return Err(format!("{app}: control and candidate share {reference:?}; build them into separate directories").into());
            }
        }
        let reference_bytes = fs::read(executable).map_err(|error| error.to_string())?;
        if reference_bytes.len() as u64 != recorded_bytes
            || identity::digest(&reference_bytes)? != control_digest
        {
            return Err(format!(
                "{app}: control executable differs from its capture; rebuild current main"
            )
            .into());
        }
        let control = identity::Artifact {
            executable,
            link_map,
        };
        let built = identity::Artifact {
            executable: &product.executable,
            link_map: &product_map,
        };
        if app == "navigation" {
            let ceiling = recorded["linked_text_bytes"]
                .as_u64()
                .ok_or("record Navigation's linked text ceiling")?;
            let (before, after, changes) = identity::text_growth(control, built)?;
            eprintln!("navigation: linked text {before} -> {after} bytes");
            for change in changes {
                eprintln!("navigation: {change}");
            }
            check_navigation_text(ceiling, after)?;
        } else if !recorded_payload_matches(recorded, control_digest, &digest) {
            let accepted = identity::compare(control, built)
                .map_err(|error| format!("{app} changes unused-feature release payload:\n{error}\nInspect the changed sections and select optional link units by use."))?;
            eprintln!("{app}: {accepted} (LC_UUID excluded)");
            let map = fs::read(link_map).map_err(|error| error.to_string())?;
            control_ledger = Some(exact_apple_tool::ledger::of_link_map(&map, recorded_bytes)?);
        } else {
            eprintln!("{app}: matches the recorded control and product digests (LC_UUID excluded)");
        }
    }
    if reordered {
        // The exact approved payload has the same executable size. The recorded section
        // and component ceilings still apply to every other payload.
        eprintln!(
            "hello: the recorded compiler reordering holds at {} bytes",
            bytes.len()
        );
        return Ok(Some(product.ledger.clone()));
    }
    identity::check_stored(app, &bytes, recorded)?;
    Ok(control_ledger)
}

fn accepted_hello_reordering(
    app: &str,
    recorded: &serde_json::Value,
    digest: &str,
    bytes: u64,
) -> bool {
    app == "hello"
        && recorded["executable_bytes"].as_u64() == Some(bytes)
        && recorded["content_sha256"] == digest
        && recorded["control_content_sha256"]
            .as_str()
            .is_some_and(|control| control != digest)
}

#[test]
fn a_recorded_hello_reordering_requires_the_exact_payload_and_size() {
    let recorded = serde_json::json!({
        "control_content_sha256": "control",
        "content_sha256": "reordered",
        "executable_bytes": 8192,
    });
    assert!(accepted_hello_reordering(
        "hello",
        &recorded,
        "reordered",
        8192
    ));
    assert!(!accepted_hello_reordering(
        "hello", &recorded, "mutated", 8192
    ));
    assert!(!accepted_hello_reordering(
        "hello",
        &recorded,
        "reordered",
        8193
    ));
    assert!(!accepted_hello_reordering(
        "notes",
        &recorded,
        "reordered",
        8192
    ));
}

fn recorded_payload_matches(recorded: &serde_json::Value, control: &str, product: &str) -> bool {
    recorded["control_content_sha256"] == control && recorded["content_sha256"] == product
}

#[test]
fn a_recorded_device_difference_requires_both_digests() {
    let recorded =
        serde_json::json!({"control_content_sha256": "control", "content_sha256": "known"});
    assert!(recorded_payload_matches(&recorded, "control", "known"));
    assert!(!recorded_payload_matches(&recorded, "control", "knoWn"));
    assert!(!recorded_payload_matches(&recorded, "controL", "known"));
}

#[path = "ratchet_inputs/identity.rs"]
mod identity;

/// Only the input and image catalogues provide the captured scroll and timer entries.
const INPUT_ENTRIES: [&str; 6] = [
    "_exact_clock_shown_create_inputs",
    "_exact_clock_shown_create_styled_inputs",
    "_exact_clock_shown_scrolled",
    "_exact_clock_shown_live_clock",
    "_exact_clock_shown_deadline",
    "_exact_clock_shown_wake",
];

fn archive_symbols(archive: &std::path::Path) -> String {
    let output = std::process::Command::new("xcrun")
        .args(["llvm-nm", "-AjCU"])
        .arg(archive)
        .output()
        .expect("read symbols from the prebuilt catalogue");
    // SDK readers can refuse compiler builtins in newer bitcode. The native object must
    // still provide the link registry.
    String::from_utf8(output.stdout).unwrap()
}

fn input_entries(symbols: &str) -> Vec<&'static str> {
    INPUT_ENTRIES
        .into_iter()
        .filter(|entry| {
            symbols
                .lines()
                .any(|line| line.ends_with(&format!(": {entry}")))
        })
        .collect()
}

fn catalogue_runner(symbols: &str, source: &str) -> std::result::Result<(), String> {
    let mut registry = Vec::new();
    let mut runners = Vec::new();
    for (object, symbol) in symbols.lines().filter_map(|line| line.split_once(": ")) {
        if symbol == "_exact_links_create" {
            registry.push(object);
        }
        if symbol.starts_with("<exact_runner::runner::Runner<")
            && symbol.contains(">>::boot_inner::<")
            && !symbol.contains("{closure")
        {
            runners.push((object, symbol));
        }
    }
    match (registry.as_slice(), runners.as_slice()) {
        ([registry], [(object, runner)]) if registry == object && runner.contains(source) => Ok(()),
        _ => Err(format!(
            "expected one {source} runner in the link registry object, found {runners:?}"
        )),
    }
}

#[test]
#[ignore = "the gate row prepares the device catalogues before running this check"]
fn only_a_catalogue_for_lists_and_timers_exports_their_entries() {
    let archive = build::catalogue_archive(false, "rust", "session").unwrap();
    let directory = archive.ancestors().nth(4).unwrap();
    let triple = archive.ancestors().nth(2).unwrap().file_name().unwrap();
    let mut count = 0;
    let mut failures = Vec::new();
    for entry in directory.read_dir().unwrap().map(|entry| entry.unwrap()) {
        if !entry.file_type().unwrap().is_dir() {
            continue;
        }
        for archive in entry
            .path()
            .join(triple)
            .join("release")
            .read_dir()
            .unwrap()
        {
            let archive = archive.unwrap().path();
            if archive.extension().is_none_or(|extension| extension != "a") {
                continue;
            }
            count += 1;
            let name = archive.file_stem().unwrap().to_str().unwrap();
            let (source, expected) = match name {
                "libexact_apple_session" | "libexact_apple_transport" => {
                    ("Declared", &INPUT_ENTRIES[..0])
                }
                "libexact_apple_shown" | "libexact_apple_images_shown" => {
                    ("CapturedInputs<false, true>", &INPUT_ENTRIES[..3])
                }
                "libexact_apple_images"
                | "libexact_apple_inputs"
                | "libexact_apple_image_reports"
                | "libexact_apple_vectors" => ("CapturedInputs<true, true>", &INPUT_ENTRIES[..]),
                _ => {
                    failures.push(format!(
                        "{}: declare the archive's expected runner and roots",
                        archive.display()
                    ));
                    continue;
                }
            };
            let symbols = archive_symbols(&archive);
            if let Err(error) = catalogue_runner(&symbols, source) {
                failures.push(format!("{}: {error}", archive.display()));
            }
            let roots = input_entries(&symbols);
            if roots != expected {
                failures.push(format!(
                    "{}: expected {expected:?}, found {roots:?}",
                    archive.display()
                ));
            }
            let seed = format!("{symbols}\nseed.o: <exact_runner::runner::Runner<ExtraRunner>>::boot_inner::<Plan>");
            if !catalogue_runner(&seed, source).is_err_and(|error| error.contains("ExtraRunner")) {
                failures.push(format!("{} accepted an extra runner", archive.display()));
            }
            if catalogue_runner(&symbols, "WrongSource").is_ok() {
                failures.push(format!("{} accepted a different source", archive.display()));
            }
        }
    }
    assert_eq!(count, 42, "{failures:#?}");
    assert!(failures.is_empty(), "{failures:#?}");
    eprintln!("{count} Apple catalogue objects each define one selected runner; refused both seeds on each");
}

#[path = "ratchet_inputs/catalogue.rs"]
mod catalogue;

#[path = "ratchet_inputs/check.rs"]
pub mod input_check;

#[path = "ratchet_inputs/requests.rs"]
mod requests;
