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
    for app in ["hello", "notes"] {
        let product: build::Product = serde_json::from_value(evidence[app].clone()).unwrap();
        if let Some(ledger) = unchanged_feature_free_product(app, &product)? {
            main_ledgers.insert(app.to_string(), ledger);
        }
    }
    let result = ratchets::check_against(&mut evidence, &main_ledgers);
    std::fs::create_dir_all(root().join("target/lane")).map_err(|e| e.to_string())?;
    std::fs::write(
        root().join("target/lane/device-ratchets.json"),
        serde_json::to_vec_pretty(&evidence).unwrap(),
    )
    .map_err(|e| e.to_string())?;
    result
}

#[path = "ratchet_inputs/check.rs"]
mod input_check;
#[test]
#[ignore = "the gate row prepares optimized host products before running this check"]
fn hello_links_no_scroll_clock_collection_or_timer() {
    input_check::check();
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
    assert_eq!(
        product.executable_bytes,
        baseline[app]["executable_bytes"].as_u64().unwrap(),
        "{app} grows without selecting the optional feature"
    );
    assert_eq!(
        identity::digest(&bytes)?,
        baseline[app]["content_sha256"].as_str().unwrap(),
        "{app} changes unused-feature release payload; select optional link units by use"
    );
    eprintln!(
        "{app}: content-identical to the device baseline (LC_UUID excluded); executable {} bytes, bundle {} bytes; raw sha256 {:x}, baseline {}",
        product.executable_bytes, product.bundle_bytes, Sha256::digest(&bytes), baseline[app]["sha256"].as_str().unwrap()
    );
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
