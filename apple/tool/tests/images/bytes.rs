use super::*;
use exact_apple_tool::ledger::{self, Ledger};
use serde::Deserialize;

#[allow(dead_code)]
#[path = "../ratchet_inputs/record.rs"]
mod record;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Limit {
    executable_bytes: u64,
    bundle_bytes: u64,
}
fn failures(name: &str, product: &build::Product, limit: &Limit, recorded: &Ledger) -> Vec<String> {
    let mut failures = ledger::check(
        name,
        &product.ledger,
        recorded,
        product.executable_bytes,
        product.bundle_bytes,
    );
    for (field, actual, ceiling) in [
        (
            "executable_bytes",
            product.executable_bytes,
            limit.executable_bytes,
        ),
        ("bundle_bytes", product.bundle_bytes, limit.bundle_bytes),
    ] {
        if actual > ceiling {
            failures.push(format!("{name}.{field}: {actual} exceeds {ceiling} by {}; record only measured feature growth",actual-ceiling));
        }
    }
    failures
}
#[test]
fn seeded_feature_byte_growth_is_refused() {
    let recorded: Ledger = [(ledger::UNOWNED.into(), 16), ("resource:fixture".into(), 8)].into();
    let mut product = build::Product {
        bundle: Default::default(),
        executable: Default::default(),
        identifier: String::new(),
        executable_bytes: 16,
        bundle_bytes: 24,
        ledger: recorded.clone(),
    };
    let limit = Limit {
        executable_bytes: 16,
        bundle_bytes: 24,
    };
    assert!(failures("images", &product, &limit, &recorded).is_empty());
    product.bundle_bytes += 1;
    *product.ledger.get_mut("resource:fixture").unwrap() += 1;
    assert!(failures("images", &product, &limit, &recorded)
        .iter()
        .any(|f| f.contains("bundle_bytes")));
}
#[test]
#[ignore = "links the image product and its data-only control and reads every ledger group"]
fn feature_bytes_follow_the_image_plan() -> Result<()> {
    let recording = record::Mode::read(&["images-control", "images"])?;
    build::prebuild(false)?;
    let source = root().join("target/image-size-source");
    fs::create_dir_all(&source).unwrap();
    fs::copy(
        root().join("apps/apple-images/app.json"),
        source.join("app.json"),
    )
    .unwrap();
    let authored = fs::read_to_string(root().join("apps/apple-images/app.contract")).unwrap();
    let mut replaced = 0;
    let control = authored
        .lines()
        .map(|line| {
            if !line.trim_start().starts_with("image ") {
                return line.to_string();
            }
            replaced += 1;
            let indent = &line[..line.len() - line.trim_start().len()];
            let size = if line.contains("width=80 height=80") {
                "width=80 height=80"
            } else if line.contains("width=80 height=40") {
                "width=80 height=40"
            } else {
                "width=40 height=40"
            };
            format!("{indent}view {size}")
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    assert!(replaced >= 5, "the control must remove every image kind");
    fs::write(source.join("app.contract"), control).unwrap();
    let limits: std::collections::BTreeMap<String, Limit> =
        toml::from_str(include_str!("../../../images/ratchets.toml")).unwrap();
    let recorded: std::collections::BTreeMap<String, Ledger> =
        toml::from_str(include_str!("../../../ledger.toml")).unwrap();
    let mut errors = vec![];
    let mut batch = recording
        .map(|mode| record::Batch::open(&root(), mode, Some(record::IMAGE_LIMITS)))
        .transpose()?;
    let mut products = std::collections::BTreeMap::new();
    for (name, path) in [
        ("images-control", source.join("app.contract")),
        ("images", root().join("apps/apple-images/app.contract")),
    ] {
        match build::build_app_from(
            Options {
                simulator: false,
                development: false,
                reference: false,
            },
            "apple-images",
            &path,
        ) {
            Ok(product) => {
                let symbols = product.bundle.with_file_name("symbols.txt");
                let symbols = fs::read_to_string(symbols).map_err(|e| e.to_string())?;
                if symbols.contains("SceneImageViewC5point6inside4with") {
                    errors.push(format!("{name}: linked the image-in-control hit override"));
                } else if let Some(batch) = &mut batch {
                    batch.product(name, &product, Vec::new())?;
                }
                errors.extend(failures(
                    name,
                    &product,
                    &limits[name],
                    recorded.get(name).unwrap_or(&Ledger::new()),
                ));
                products.insert(name, product);
            }
            Err(e) => errors.push(format!("{name}: {e}")),
        }
    }
    let out = root().join("target/image-size");
    fs::create_dir_all(&out).unwrap();
    fs::write(
        out.join("products.json"),
        serde_json::to_vec_pretty(&products).unwrap(),
    )
    .unwrap();
    if let (Some(control), Some(product)) = (products.get("images-control"), products.get("images"))
    {
        let groups: std::collections::BTreeSet<_> =
            control.ledger.keys().chain(product.ledger.keys()).collect();
        let deltas: std::collections::BTreeMap<_, _> = groups
            .into_iter()
            .map(|g| {
                (
                    g,
                    i128::from(*product.ledger.get(g).unwrap_or(&0))
                        - i128::from(*control.ledger.get(g).unwrap_or(&0)),
                )
            })
            .collect();
        fs::write(
            out.join("feature.json"),
            serde_json::to_vec_pretty(&deltas).unwrap(),
        )
        .unwrap();
        eprintln!(
            "image feature: executable {:+} bytes; bundle {:+} bytes; control {}, product {}",
            i128::from(product.executable_bytes) - i128::from(control.executable_bytes),
            i128::from(product.bundle_bytes) - i128::from(control.bundle_bytes),
            control.executable_bytes,
            product.executable_bytes
        );
    }
    if let Some(batch) = batch {
        if let Err(error) = batch.finish(None) {
            errors.push(error.to_string());
        }
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
    Ok(())
}
