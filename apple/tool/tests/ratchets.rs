use exact_apple_tool::{
    artifact,
    build::{self, Options},
    envelope, qualification_outcome, ratchets, root, Result,
};
use serde_json::Value;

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
        let product=build::build(Options {reference,simulator:false,development:false})?;
        evidence[name]=serde_json::to_value(product).unwrap();
    }
    ratchets::check(&mut evidence)?;
    std::fs::write(root().join("target/lane/device-ratchets.json"),serde_json::to_vec_pretty(&evidence).unwrap()).map_err(|e|e.to_string())?;
    Ok(())
}
