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
    for (name, app) in [("notes", "notes"), ("images", "apple-images")] {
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
    assert!(["hello", "reference", "notes", "images"]
        .iter()
        .all(|name| evidence.get(name).is_some()));
    let mut main_ledgers = std::collections::BTreeMap::new();
    let mut failures = Vec::new();
    let recorded: std::collections::BTreeMap<String, exact_apple_tool::ledger::Ledger> =
        toml::from_str(include_str!("../../ledger.toml")).unwrap();
    for app in ["hello", "notes", "images"] {
        let product: build::Product = serde_json::from_value(evidence[app].clone()).unwrap();
        let swift = product.ledger.get("swift:ExactHello").copied().unwrap_or(0);
        let was = recorded[app].get("swift:ExactHello").copied().unwrap_or(0);
        eprintln!("{app}: executable {} bytes, bundle {} bytes; Swift {swift} bytes, recorded {was}, difference {:+} bytes",product.executable_bytes,product.bundle_bytes,swift as i64-was as i64);
        match unchanged_feature_free_product(app, &product) {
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

fn unchanged_feature_free_product(
    app: &str,
    product: &build::Product,
) -> Result<Option<exact_apple_tool::ledger::Ledger>> {
    use sha2::{Digest, Sha256};
    use std::{fs, path::Path};
    let control = std::env::var_os("EXACT_IMAGE_MAIN_PRODUCTS")
        .map(std::fs::read_to_string)
        .transpose()
        .map_err(|error| error.to_string())?
        .map(|text| serde_json::from_str::<serde_json::Value>(&text))
        .transpose()
        .map_err(|error| error.to_string())?;
    let bytes = fs::read(&product.executable).map_err(|e| e.to_string())?;
    let Some(baseline) = control.as_ref().and_then(|products| products.get(app)) else {
        let stored: serde_json::Value =
            serde_json::from_str(include_str!("images/main-products.json"))
                .map_err(|error| error.to_string())?;
        let baseline = stored
            .get(app)
            .ok_or_else(|| format!("{app} has no device baseline; record its product"))?;
        identity::check_stored(app, &bytes, baseline)?;
        return Ok(None);
    };
    let digest = identity::digest(&bytes)?;
    let recorded_bytes = baseline["executable_bytes"]
        .as_u64()
        .ok_or_else(|| format!("{app} baseline needs executable_bytes"))?;
    let recorded_digest = baseline["content_sha256"]
        .as_str()
        .ok_or_else(|| format!("{app} baseline needs content_sha256"))?;
    eprintln!(
        "{app}: executable {} bytes, bundle {} bytes; content sha256 {digest}, baseline {recorded_digest}; raw sha256 {:x}",
        product.executable_bytes, product.bundle_bytes, Sha256::digest(&bytes)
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
        let canonical =
            |path| fs::canonicalize(path).map_err(|error| format!("read {path:?}: {error}"));
        if canonical(reference)? == canonical(candidate)? {
            return Err(format!("{app}: control and candidate share {reference:?}; build them into separate directories").into());
        }
    }
    let reference_bytes = fs::read(executable).map_err(|error| error.to_string())?;
    if reference_bytes.len() as u64 != recorded_bytes
        || identity::digest(&reference_bytes)? != recorded_digest
    {
        return Err(format!(
            "{app}: control executable differs from its capture; rebuild current main"
        )
        .into());
    }
    let accepted = identity::compare(
        identity::Artifact { executable, link_map },
        identity::Artifact { executable: &product.executable, link_map: &product_map },
    ).map_err(|error| format!("{app} changes unused-feature release payload:\n{error}\nInspect the changed sections and select optional link units by use."))?;
    eprintln!("{app}: {accepted} (LC_UUID excluded)");

    // Use the qualified control's pre-strip attribution for the component ceilings.
    let map = fs::read(link_map).map_err(|error| error.to_string())?;
    exact_apple_tool::ledger::of_link_map(&map, recorded_bytes).map(Some)
}

#[path = "ratchet_inputs/identity.rs"]
mod identity;

/// The list, scroll view and timer entries are linked by use (LLP 1172.006 E12): the session and
/// transport catalogues, which an app with none of them links, export none of them, so neither
/// they nor the engine's input part they boot are alive while that archive is optimised whole. The input catalogue exports each one,
/// and is the seed this check must refuse by name.
const INPUT_ENTRIES: [&str; 6] = [
    "_exact_session_create_inputs",
    "_exact_session_create_styled_inputs",
    "_exact_session_scrolled",
    "_exact_session_live_clock",
    "_exact_session_deadline",
    "_exact_session_wake",
];
fn input_entries(archive: &str) -> Vec<&'static str> {
    let path = build::catalogue_archive(false, "rust", archive).unwrap();
    let output = std::process::Command::new("nm")
        .args(["-gjU"])
        .arg(&path)
        .output()
        .expect("run nm on the prebuilt catalogue");
    // The archive's bitcode members are newer than the SDK's reader, so nm reports them and
    // exits nonzero; the optimised object it does read carries every export.
    let symbols = String::from_utf8_lossy(&output.stdout);
    assert!(
        symbols.lines().any(|line| line == "_exact_session_create"),
        "nm read no session export from {}; run the unit's prepare command",
        path.display()
    );
    INPUT_ENTRIES
        .into_iter()
        .filter(|entry| symbols.lines().any(|line| line == *entry))
        .collect()
}
#[test]
#[ignore = "the gate row prepares the device catalogues before running this check"]
fn only_a_catalogue_for_lists_and_timers_exports_their_entries() {
    assert_eq!(
        input_entries("inputs"),
        INPUT_ENTRIES,
        "the seed: the input catalogue must be refused naming every entry"
    );
    assert_eq!(
        input_entries("images"),
        INPUT_ENTRIES,
        "an image app with a list needs them"
    );
    for archive in ["session", "transport"] {
        let reached = input_entries(archive);
        assert!(
            reached.is_empty(),
            "the {archive} catalogue exports {reached:?}; an app with no list and no timer links \
             it, so keep those entries in the input catalogue"
        );
    }
}

#[path = "ratchet_inputs/catalogue.rs"]
mod catalogue;

#[path = "ratchet_inputs/check.rs"]
pub mod input_check;

#[path = "ratchet_inputs/requests.rs"]
mod requests;
