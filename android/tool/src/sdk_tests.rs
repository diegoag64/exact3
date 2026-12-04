use super::*;
use std::{fs, time::Instant};

#[test]
#[ignore = "requires Android SDK 36, NDK, and JDK"]
fn hourly_builds_and_verifies_both_apks() {
    let workspace = workspace().unwrap();
    let start = Instant::now();
    let sdk = sdk::Sdk::resolve(&workspace).unwrap();
    let elapsed = start.elapsed();
    println!("Android preflight: {:.3} s", elapsed.as_secs_f64());
    assert!(elapsed.as_secs_f64() < 1.0, "preflight took {elapsed:?}");
    for tool in [&sdk.d8, &sdk.apksigner] {
        let command = sdk.command(tool);
        let (_, path) = command
            .get_envs()
            .find(|(name, _)| *name == "PATH")
            .unwrap();
        assert_eq!(
            std::env::split_paths(path.unwrap()).next().as_deref(),
            sdk.javac.parent()
        );
    }

    let ledger = ledger::Ledger::read(include_str!("../../ledger.toml")).unwrap();
    let scratch = tempfile::tempdir().unwrap();
    for product in [Product::Reference, Product::Hello] {
        let start = Instant::now();
        let sizes = build(product, scratch.path()).unwrap();
        let artifact = scratch.path().join(product.apk_name());
        assert_eq!(sizes.apk, artifact.metadata().unwrap().len());
        assert_eq!(
            sizes.apk,
            sizes.library
                + sizes.dex
                + sizes.resources
                + sizes.plan
                + sizes.signature
                + sizes.zip_overhead
        );
        assert_eq!(sizes.library > 0, matches!(product, Product::Hello));
        assert_eq!(sizes.plan > 0, matches!(product, Product::Hello));
        assert!(sizes.dex > 0 && sizes.resources > 0 && sizes.signature > 0);
        println!(
            "{product:?} {sizes:?} ({:.3} s)",
            start.elapsed().as_secs_f64()
        );
        if matches!(product, Product::Reference) {
            let ceiling = ledger.ceiling(product);
            assert_eq!(
                verify::verify_apk(&sdk, &artifact, product, ceiling).unwrap(),
                sizes
            );
            let mut bytes = fs::read(&artifact).unwrap();
            let dex: Vec<_> = bytes
                .windows(4)
                .enumerate()
                .filter_map(|(index, magic)| (magic == b"dex\n").then_some(index))
                .collect();
            let [offset] = dex.as_slice() else {
                panic!("expected one stored DEX payload")
            };
            bytes[offset + 8] ^= 1;
            let damaged = scratch.path().join("damaged.apk");
            fs::write(&damaged, bytes).unwrap();
            let error = verify::verify_apk(&sdk, &damaged, product, ceiling).unwrap_err();
            assert!(error.starts_with("verify APK signature failed"), "{error}");
            println!("signed payload seed refused: {error}");
        }
    }
}
