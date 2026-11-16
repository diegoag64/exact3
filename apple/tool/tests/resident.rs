use exact_apple_tool::{
    build::{self, Options},
    root, Result,
};
#[test]
#[ignore = "links release and development simulator byte specimens"]
fn resident_development_bytes() -> Result<()> {
    build::prebuild(true)?;
    build::prebuild_resident()?;
    let release = build::build_app(
        Options {
            simulator: true,
            development: false,
            reference: false,
        },
        "notes",
    )?;
    let development =
        build::build_resident("bytes", &root().join("target/skelios/resident-bytes"))?;
    let value = serde_json::json!({"release":release,"development":development,
        "added_executable_bytes":development.executable_bytes as i64-release.executable_bytes as i64,
        "added_bundle_bytes":development.bundle_bytes as i64-release.bundle_bytes as i64});
    std::fs::write(
        root().join("target/ioshost-development-bytes.json"),
        serde_json::to_vec_pretty(&value).unwrap(),
    )
    .unwrap();
    eprintln!(
        "development adds {} executable bytes, {} bundle bytes",
        value["added_executable_bytes"], value["added_bundle_bytes"]
    );
    Ok(())
}

#[test]
#[ignore = "links the device release byte specimens"]
fn token_edits_link_no_device_release_bytes() -> Result<()> {
    build::prebuild(false)?;
    let (hello, _, _, notes) = build::byte_specimens(Options {
        simulator: false,
        development: false,
        reference: false,
    })?;
    let value = serde_json::json!({"hello":hello,"notes":notes});
    std::fs::write(
        root().join("target/ios-token-release-after.json"),
        serde_json::to_vec_pretty(&value).unwrap(),
    )
    .unwrap();
    let ledgers: std::collections::BTreeMap<String, exact_apple_tool::ledger::Ledger> =
        toml::from_str(include_str!("../../ledger.toml")).unwrap();
    let limits: toml::Value = toml::from_str(include_str!("../../ratchets.toml")).unwrap();
    // These measured ceilings retain atomic refusal: a refused turn leaves the session usable.
    let mut failures = Vec::new();
    for (name, product, executable, bundle) in [
        (
            "hello",
            &hello,
            limits["device"]["hello"]["executable_bytes"]
                .as_integer()
                .unwrap() as u64,
            limits["device"]["hello"]["bundle_bytes"]
                .as_integer()
                .unwrap() as u64,
        ),
        // +20,304 measured bytes buy the shared text-style row and its UIKit projection.
        // Main specimens: 4,587,800 executable bytes and 4,593,641 bundle bytes.
        ("notes", &notes, 4_608_104, 4_613_945),
    ] {
        failures.extend(exact_apple_tool::ledger::check(
            name,
            &product.ledger,
            &ledgers[name],
            product.executable_bytes,
            product.bundle_bytes,
        ));
        for (field, now, limit) in [
            ("executable", product.executable_bytes, executable),
            ("bundle", product.bundle_bytes, bundle),
        ] {
            if now > limit {
                failures.push(format!(
                    "{name} {field}: {now} exceeds {limit}; remove bytes"
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    eprintln!(
        "device release executable/bundle: hello {}/{}, notes {}/{}",
        hello.executable_bytes, hello.bundle_bytes, notes.executable_bytes, notes.bundle_bytes
    );
    Ok(())
}
