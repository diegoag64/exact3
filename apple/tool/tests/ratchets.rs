use exact_apple_tool::{
    artifact,
    build::{self, Options},
    envelope, qualification_outcome, ratchets, root, Result,
};
use serde_json::Value;

#[test]
fn device_byte_acceptance_refuses_one_extra_byte() -> Result<()> {
    let limits: toml::Value = toml::from_str(include_str!("../../ratchets.toml")).unwrap();
    let ledgers: std::collections::BTreeMap<String, exact_apple_tool::ledger::Ledger> =
        toml::from_str(include_str!("../../ledger.toml")).unwrap();
    let mut evidence = serde_json::json!({});
    for name in ["hello", "reference"] {
        let executable = limits["device"][name]["executable_bytes"]
            .as_integer()
            .unwrap() as u64;
        let bundle = limits["device"][name]["bundle_bytes"].as_integer().unwrap() as u64;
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
    for field in ["executable_bytes", "bundle_bytes"] {
        let mut seed = evidence.clone();
        seed["hello"][field] = (seed["hello"][field].as_u64().unwrap() + 1).into();
        let resource = seed["hello"]["ledger"]["resource:fixture"]
            .as_u64()
            .unwrap();
        let resource = if field == "executable_bytes" {
            let residual = &mut seed["hello"]["ledger"][exact_apple_tool::ledger::UNOWNED];
            *residual = (residual.as_u64().unwrap() + 1).into();
            resource - 1
        } else {
            resource + 1
        };
        seed["hello"]["ledger"]["resource:fixture"] = resource.into();
        let error = ratchets::check(&mut seed).unwrap_err().to_string();
        assert!(error.contains(&format!("device.hello.{field}")), "{error}");
        assert!(
            error.contains("difference +1 bytes exceeds its ceiling"),
            "{error}"
        );
    }
    Ok(())
}

#[test]
#[ignore = "requires the simulator launch record and device link; outside the host gate"]
fn measured_device_bytes_ledger_and_applier_follow_the_ratchets() -> Result<()> {
    let started = std::time::Instant::now();
    build::prebuild(false)?;
    let mut evidence: Value = serde_json::from_slice(
        &std::fs::read(root().join("target/skelios/evidence/qualification.json"))
            .map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    for (name, reference) in [("hello", false), ("reference", true)] {
        let product = build::build(Options {
            reference,
            simulator: false,
            development: false,
        })?;
        evidence[name] = serde_json::to_value(product).map_err(|e| e.to_string())?;
    }
    ratchets::check(&mut evidence)?;
    let mut artifacts = Vec::new();
    for relative in [
        "evidence/qualification.json",
        "evidence/hello.json",
        "evidence/hello.png",
        "evidence/two.json",
        "evidence/after-two.json",
        "evidence/two-before-free.png",
        "evidence/two-after-free.png",
        "evidence/reference.png",
        "device-hello-release/Hello.app/Hello",
        "device-hello-release/link.map",
        "device-reference-release/Hello.app/Hello",
    ] {
        artifacts.push(artifact(&root().join("target/skelios").join(relative))?);
    }
    let mut receipt = envelope(
        "test",
        started,
        Ok(qualification_outcome(evidence, artifacts)),
    );
    receipt.receipt.input = serde_json::json!({"host": "ios", "mode": "device-ratchet-recheck", "simulatorEvidence": "target/skelios/evidence/qualification.json"});
    std::fs::write(
        root().join("target/skelios/ratchet-envelope.json"),
        serde_json::to_vec_pretty(&receipt).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

#[test]
#[ignore = "links the current device products and checks their measured bytes"]
fn current_device_products_stay_within_their_ceilings() -> Result<()> {
    build::prebuild(false)?;
    let mut evidence = serde_json::json!({});
    for (name, reference) in [("hello", false), ("reference", true)] {
        let product = build::build(Options {
            reference,
            simulator: false,
            development: false,
        })?;
        evidence[name] = serde_json::to_value(product).unwrap();
    }
    ratchets::check(&mut evidence)?;
    std::fs::create_dir_all(root().join("target/lane")).map_err(|e| e.to_string())?;
    std::fs::write(
        root().join("target/lane/device-ratchets.json"),
        serde_json::to_vec_pretty(&evidence).unwrap(),
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}
