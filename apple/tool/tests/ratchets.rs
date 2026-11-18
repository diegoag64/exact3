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
    evidence["notes"] = serde_json::to_value(build::build_app(
        Options {
            reference: false,
            simulator: false,
            development: false,
        },
        "notes",
    )?)
    .unwrap();
    assert!(["hello", "reference", "notes"]
        .iter()
        .all(|name| evidence.get(name).is_some()));
    let mut main_ledgers = std::collections::BTreeMap::new();
    let mut failures = Vec::new();
    let recorded: std::collections::BTreeMap<String, exact_apple_tool::ledger::Ledger> =
        toml::from_str(include_str!("../../ledger.toml")).unwrap();
    for app in ["hello", "notes"] {
        let product: build::Product = serde_json::from_value(evidence[app].clone()).unwrap();
        let swift = product.ledger.get("swift:ExactHello").copied().unwrap_or(0);
        let was = recorded[app].get("swift:ExactHello").copied().unwrap_or(0);
        eprintln!("{app}: executable {} bytes; Swift {swift} bytes, recorded {was}, difference {:+} bytes",product.executable_bytes,swift as i64-was as i64);
        match unchanged_feature_free_product(app, &product) {
            Ok(Some(ledger)) => {
                main_ledgers.insert(app.to_string(), ledger);
            }
            Ok(None) => {}
            Err(error) => failures.push(error.to_string()),
        }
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

#[path = "ratchet_inputs/check.rs"]
#[allow(dead_code)]
mod input_check;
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
    let baseline_text = match std::env::var_os("EXACT_IMAGE_MAIN_PRODUCTS") {
        Some(path) => std::fs::read_to_string(path).map_err(|e| e.to_string())?,
        None => include_str!("images/main-products.json").to_string(),
    };
    let baseline: serde_json::Value =
        serde_json::from_str(&baseline_text).map_err(|e| e.to_string())?;
    let bytes = std::fs::read(&product.executable).map_err(|e| e.to_string())?;
    let digest = identity::digest(&bytes)?;
    let recorded_bytes = baseline[app]["executable_bytes"].as_u64().unwrap();
    let recorded_digest = baseline[app]["content_sha256"].as_str().unwrap();
    eprintln!(
        "{app}: executable {} bytes, bundle {} bytes; content sha256 {digest}, baseline {recorded_digest}; raw sha256 {:x}",
        product.executable_bytes, product.bundle_bytes, Sha256::digest(&bytes)
    );
    if product.executable_bytes != recorded_bytes || digest != recorded_digest {
        return Err(format!(
            "{app} changes unused-feature release payload (LC_UUID excluded): executable {} bytes, baseline {recorded_bytes}, difference {:+} bytes; select optional link units by use",
            product.executable_bytes,
            product.executable_bytes as i64 - recorded_bytes as i64
        ).into());
    }
    eprintln!("{app}: content-identical to the device baseline (LC_UUID excluded)");
    // A byte-identical current-main product also supplies its pre-strip symbol attribution.
    // Local symbol folding may differ from a recorded ledger without changing shipped bytes.
    baseline[app]["link_map"]
        .as_str()
        .map(|path| {
            let map = std::fs::read(path).map_err(|e| e.to_string())?;
            exact_apple_tool::ledger::of_link_map(&map, product.executable_bytes)
        })
        .transpose()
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
    let path = root().join(format!(
        "target/skelios/rust/aarch64-apple-ios/release/libexact_apple_{archive}.a"
    ));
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

#[path = "ratchet_inputs/requests.rs"]
mod requests;
