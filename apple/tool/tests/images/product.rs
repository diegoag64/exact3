use super::*;
#[test]
#[ignore = "builds and presents the image product on a dedicated simulator"]
fn image_product_compares_uikit_data_replacement_retirement_and_cached_revision() -> Result<()> {
    crate::hourly::catalogue(true)?;
    let server = network::Server::start();
    let source = root().join("target/aimg1-product-source");
    fs::create_dir_all(source.join("assets")).unwrap();
    let template = fs::read_to_string(root().join("apps/apple-images/app.contract")).unwrap();
    assert_eq!(
        template.matches("http://127.0.0.1:1").count(),
        4,
        "restore the fixture's four image/data endpoints"
    );
    fs::write(
        source.join("app.contract"),
        template.replace("http://127.0.0.1:1", &server.base),
    )
    .unwrap();
    fs::copy(
        root().join("apps/apple-images/app.json"),
        source.join("app.json"),
    )
    .unwrap();
    fs::copy(
        root().join("apps/apple-images/assets/sample.png"),
        source.join("assets/sample.png"),
    )
    .unwrap();
    fs::write(
        source.join("assets/reference-large.png"),
        network::png(4000, 2000),
    )
    .unwrap();
    fs::write(
        source.join("assets/reference-small.png"),
        network::png(40, 20),
    )
    .unwrap();
    fs::write(
        source.join("assets/image-schema.json"),
        serde_json::to_vec(&super::schema::cases()).unwrap(),
    )
    .unwrap();
    let product = build::build_app_from(
        Options {
            simulator: true,
            development: true,
            reference: false,
        },
        "apple-images",
        &source.join("app.contract"),
    )?;
    let mut device = Simulator::named(&format!("aimg1-product-{}", std::process::id()))?;
    let result = (|| -> Result<()> {
        device.install(&product)?;
        let mut observations = vec![];
        for (seed, refusal) in [
            ("control", ""),
            ("image-retired-view", "retired-image-view"),
            ("image-stale-response", "product-stale-reply"),
            ("image-cache-over-budget", "decoded-cache-bound"),
        ] {
            let docs = device.documents(&product)?;
            let report = docs.join("image-product.json");
            if report.exists() {
                fs::remove_file(&report).unwrap();
            }
            let pid = device.start(&product, &["--image-suite", "--applier-seed", seed])?;
            let row = device.tree(&product, "image-product.json", pid)?;
            device.stop(pid)?;
            let out = root().join("target/aimg1-product");
            fs::create_dir_all(&out).unwrap();
            fs::write(out.join(format!("{seed}.json")), serde_json::to_vec_pretty(&serde_json::json!({"observation":row,"requests":*server.counts.lock().unwrap()})).unwrap()).unwrap();
            let failures = row["failures"]
                .as_array()
                .ok_or("product report has no failures array")?;
            if refusal.is_empty() {
                assert!(
                    failures.is_empty(),
                    "product failures: {failures:?}; cached {}",
                    row["cached"]
                );
                assert_eq!(row["comparisons"], 12);
                assert!(row["schemaComparisons"].as_u64().unwrap() >= 44);
                assert_eq!(row["cached"]["configured"].as_array().unwrap().len(), 12);
                assert!(
                    row["refusal"].as_str().unwrap().is_empty(),
                    "product failures: {failures:?}; cached {}",
                    row["cached"]
                );
            } else {
                assert!(
                    failures
                        .iter()
                        .any(|f| f.as_str().is_some_and(|f| f.contains(refusal))),
                    "seed {seed} escaped: {row}"
                );
            }
            eprintln!(
                "image product {seed}: {} comparisons, failures {failures:?}, cached {} ms",
                row["comparisons"], row["cached"]["milliseconds"]
            );
            observations.push(serde_json::json!({"seed":seed,"observation":row}));
        }
        assert!(
            server
                .counts
                .lock()
                .unwrap()
                .get("/rows")
                .copied()
                .unwrap_or(0)
                > 0,
            "the product must receive real row data"
        );
        fs::create_dir_all(root().join("target/aimg1-product")).unwrap();
        fs::write(
            root().join("target/aimg1-product/readbacks.json"),
            serde_json::to_vec_pretty(&observations).unwrap(),
        )
        .unwrap();
        Ok(())
    })();
    let deleted = device.delete();
    result?;
    deleted
}
