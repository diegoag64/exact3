use exact_apple_tool::{build::resident::Resident, root};

#[test]
fn resident_accepts_hello_and_notes() {
    let mut failures = Vec::new();
    for app in ["hello", "notes"] {
        if let Err(error) = Resident::check("source-check", &root().join("apps").join(app)) {
            failures.push(format!("{app}: {error}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
#[ignore = "links release products and compares a saved baseline from this tree"]
fn resident_release_products_are_byte_identical() {
    use exact_apple_tool::build::{self, Options};
    let baseline = root().join("target/resident-release-before");
    assert!(
        baseline.is_dir(),
        "capture the pre-change hello and notes release bundles first"
    );
    let options = Options {
        simulator: false,
        development: false,
        reference: false,
    };
    for app in ["hello", "notes"] {
        let product = build::build_app(options, app).unwrap();
        let before = baseline.join(format!("{app}.app"));
        let files: Vec<_> = std::fs::read_dir(&product.bundle)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(files.len(), std::fs::read_dir(&before).unwrap().count());
        for name in files {
            assert_eq!(
                std::fs::read(product.bundle.join(&name)).unwrap(),
                std::fs::read(before.join(&name)).unwrap(),
                "{app}: {name:?}"
            );
        }
        eprintln!(
            "{app}: byte-identical; executable {}, bundle {} bytes",
            product.executable_bytes, product.bundle_bytes
        );
    }
}
