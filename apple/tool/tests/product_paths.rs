use exact_apple_tool::{
    build::{self, Options, Product},
    root, Result,
};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, path::Path, process::Command};

fn files(base: &Path, dir: &Path, result: &mut BTreeMap<String, String>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files(base, &path, result);
        } else {
            result.insert(
                path.strip_prefix(base).unwrap().display().to_string(),
                format!("{:x}", Sha256::digest(fs::read(path).unwrap())),
            );
        }
    }
}
fn compare(left: &serde_json::Value, right: &serde_json::Value) -> Vec<String> {
    let mut errors = vec![];
    for app in ["hello", "notes"] {
        let a = &left[app]["files"];
        let b = &right[app]["files"];
        for key in a
            .as_object()
            .unwrap()
            .keys()
            .chain(b.as_object().unwrap().keys())
        {
            if a[key] != b[key] {
                errors.push(format!("{app}/{key}: {} != {}", a[key], b[key]));
            }
        }
    }
    errors.sort();
    errors.dedup();
    errors
}
#[test]
fn changed_bundle_byte_is_refused() {
    let original = serde_json::json!({"hello":{"files":{"Hello":"a","hello.plan":"b"}},"notes":{"files":{"Hello":"c"}}});
    assert!(compare(&original, &original).is_empty());
    for file in ["Hello", "hello.plan"] {
        let mut seed = original.clone();
        seed["hello"]["files"][file] = "changed-byte".into();
        assert_eq!(compare(&original, &seed).len(), 1);
    }
}
#[test]
#[ignore = "builds the real device catalogues and captures complete unsigned bundles"]
fn capture_device_products() -> Result<()> {
    let Some(destination) = std::env::var_os("EXACT_PATH_PRODUCTS") else {
        return Ok(());
    };
    build::prebuild(false)?;
    let mut products = serde_json::json!({});
    for app in ["hello", "notes"] {
        let product: Product = build::build_app(
            Options {
                simulator: false,
                development: false,
                reference: false,
            },
            app,
        )?;
        fs::copy(
            &product.executable,
            Path::new(&destination).with_extension(format!("{app}.bin")),
        )
        .unwrap();
        let mut hashes = BTreeMap::new();
        files(&product.bundle, &product.bundle, &mut hashes);
        products[app] = serde_json::json!({"product":product,"files":hashes});
    }
    fs::write(destination, serde_json::to_vec_pretty(&products).unwrap()).unwrap();
    Ok(())
}
fn command(dir: &Path, program: &str, args: &[&str]) {
    let output = Command::new(program)
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{program} {args:?}: {}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
fn capture(dir: &Path, destination: &Path) -> serde_json::Value {
    let output = Command::new("cargo")
        .args([
            "test",
            "-p",
            "exact-apple-tool",
            "--test",
            "product_paths",
            "capture_device_products",
            "--",
            "--ignored",
            "--exact",
            "--nocapture",
        ])
        .env("EXACT_PATH_PRODUCTS", destination)
        .env("CARGO_TARGET_DIR", dir.join("target"))
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&fs::read(destination).unwrap()).unwrap()
}
struct Checkout(std::path::PathBuf);
impl Drop for Checkout {
    fn drop(&mut self) {
        command(
            &root(),
            "git",
            &["worktree", "remove", "--force", self.0.to_str().unwrap()],
        );
    }
}
#[test]
#[ignore = "hourly: builds device products in two checkout paths and compares every bundle file"]
fn device_products_ignore_checkout_path() {
    let root = root();
    let reference = std::env::var("EXACT_PATH_REFERENCE").ok();
    let out = root.join(if reference.is_some() {
        "target/path-reference-products"
    } else {
        "target/path-products"
    });
    fs::create_dir_all(&out).unwrap();
    let checkout = Checkout(root.join(format!(
        "target/device-path-check-with-a-longer-worktree-name-{}",
        std::process::id()
    )));
    command(
        &root,
        "git",
        &[
            "worktree",
            "add",
            "--detach",
            checkout.0.to_str().unwrap(),
            reference.as_deref().unwrap_or("HEAD"),
        ],
    );
    // Check the working tree, including an uncommitted change under review.
    let patch = Command::new("git")
        .args(["diff", "--binary", "HEAD"])
        .current_dir(&root)
        .output()
        .unwrap();
    assert!(patch.status.success());
    if reference.is_none() && !patch.stdout.is_empty() {
        let path = out.join("working.patch");
        fs::write(&path, patch.stdout).unwrap();
        command(&checkout.0, "git", &["apply", path.to_str().unwrap()]);
    }
    fs::copy(
        root.join("apple/tool/tests/product_paths.rs"),
        checkout.0.join("apple/tool/tests/product_paths.rs"),
    )
    .unwrap();
    let left = capture(&root, &out.join("original.json"));
    let right = capture(&checkout.0, &out.join("longer.json"));
    for app in ["hello", "notes"] {
        eprintln!(
            "{app}: original {} longer {}",
            left[app]["files"]["Hello"], right[app]["files"]["Hello"]
        );
    }
    let errors = compare(&left, &right);
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}
