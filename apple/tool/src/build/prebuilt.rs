//! One simulator resident executable; app inputs are stamped after the cache lookup.
use super::*;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

include!("../../../link_table.rs");

pub(super) fn links() -> (String, String) {
    macro_rules! emit {
        ($($name:ident => $field:ident [$catalogue:ident]),*) => {{
            let mut header = "void *exact_links_create(void);\n".to_string();
            let mut swift = "import UIKit\nfunc appLinks() -> UnsafeMutableRawPointer {\n let links = exact_links_create()!\n".to_string();
            $(header += concat!("void exact_links_", stringify!($name), "(void *);\n");
              swift += concat!(" exact_links_", stringify!($name), "(links)\n");)*
            // The resident host reads accessibility through scene receipts.
            header += "void exact_links_accessibility_receipts(void *);\n";
            swift += " exact_links_accessibility_receipts(links)\n";
            swift += " return links\n}\n";
            (header, swift)
        }};
    }
    apple_links!(emit)
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Content, toolchain and SDK identity; app plans and worktree locations are absent.
pub fn key() -> Result<String> {
    key_with(|file| fs::read(file))
}

fn key_with(read: impl Fn(&Path) -> std::io::Result<Vec<u8>>) -> Result<String> {
    selected_key(false, read)
}

pub(super) fn archive(calls: bool) -> &'static str {
    if calls {
        "rust-app-calls"
    } else {
        "rust-vectors-native"
    }
}

fn selected_key(calls: bool, read: impl Fn(&Path) -> std::io::Result<Vec<u8>>) -> Result<String> {
    let mut packages = vec!["exact-apple-development", "exact-apple-tool"];
    if calls {
        packages.push("exact-engine-calls");
    }
    input_key(
        &packages,
        "iphonesimulator",
        if calls {
            "arm64-apple-ios16.0-simulator;resident-app-calls-v1"
        } else {
            "arm64-apple-ios16.0-simulator;resident-all-v1"
        },
        read,
    )
}

pub(super) fn input_key(
    names: &[&str],
    sdk_name: &str,
    recipe: &str,
    read: impl Fn(&Path) -> std::io::Result<Vec<u8>>,
) -> Result<String> {
    let workspace = root();
    let metadata: serde_json::Value = serde_json::from_str(&run(
        "cargo",
        &strings(&["metadata", "--locked", "--offline", "--format-version", "1"]),
    )?)
    .map_err(|e| e.to_string())?;
    let packages = metadata["packages"]
        .as_array()
        .ok_or("cargo metadata lacks packages")?;
    let nodes = metadata["resolve"]["nodes"]
        .as_array()
        .ok_or("cargo metadata lacks resolved dependencies")?;
    let mut pending = names
        .iter()
        .map(|name| {
            packages
                .iter()
                .find(|p| p["name"] == *name && p["source"].is_null())
                .and_then(|p| p["id"].as_str())
                .ok_or_else(|| format!("missing workspace package {name}"))
        })
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let mut selected = BTreeSet::new();
    let mut roots = BTreeSet::new();
    while let Some(id) = pending.pop() {
        if !selected.insert(id) {
            continue;
        }
        let package = packages
            .iter()
            .find(|p| p["id"] == id)
            .ok_or("resolved package is missing")?;
        if package["source"].is_null() {
            let manifest = Path::new(
                package["manifest_path"]
                    .as_str()
                    .ok_or("package lacks manifest")?,
            );
            roots.insert(
                manifest
                    .parent()
                    .ok_or("manifest lacks directory")?
                    .strip_prefix(&workspace)
                    .map_err(|e| e.to_string())?,
            );
        }
        let node = nodes
            .iter()
            .find(|n| n["id"] == id)
            .ok_or("resolved dependency node is missing")?;
        for dependency in node["deps"]
            .as_array()
            .ok_or("resolved dependency list is missing")?
        {
            let kinds = dependency["dep_kinds"]
                .as_array()
                .ok_or("resolved dependency lacks kind")?;
            if kinds
                .iter()
                .any(|kind| kind["kind"].as_str() != Some("dev"))
            {
                pending.push(
                    dependency["pkg"]
                        .as_str()
                        .ok_or("resolved dependency lacks package id")?,
                );
            }
        }
    }
    let mut args = strings(&[
        "ls-files",
        "--cached",
        "--others",
        "--exclude-standard",
        "-z",
        "--",
    ]);
    args.extend(roots.iter().map(|p| p.display().to_string()));
    args.extend(strings(&[
        "Cargo.toml",
        "Cargo.lock",
        "rust-toolchain.toml",
        ".cargo/config",
        ".cargo/config.toml",
    ]));
    let files = run("git", &args)?;
    let mut hash = Sha256::new();
    for file in files.split_terminator('\0').collect::<BTreeSet<_>>() {
        let path = Path::new(file);
        if path
            .components()
            .any(|c| matches!(c.as_os_str().to_str(), Some("benches" | "target")))
            || (path.components().any(|c| c.as_os_str() == "tests")
                && !file.starts_with("apple/tool/tests/accessibility/")
                && file != "apple/tool/tests/images/MixedChecks.swift")
            || file.ends_with("_tests.rs")
            || file.ends_with(".md")
        {
            continue;
        }
        hash.update((file.len() as u64).to_le_bytes());
        hash.update(file.as_bytes());
        let bytes = read(&workspace.join(path))
            .map_err(|e| format!("host input {file}: {e}; restore the input before rebuilding"))?;
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
    }
    for name in [
        "RUSTFLAGS",
        "CARGO_ENCODED_RUSTFLAGS",
        "RUSTC",
        "RUSTC_WRAPPER",
        "RUSTC_WORKSPACE_WRAPPER",
        "CARGO_BUILD_RUSTFLAGS",
        "IPHONEOS_DEPLOYMENT_TARGET",
        "CARGO_TARGET_AARCH64_APPLE_IOS_RUSTFLAGS",
        "CARGO_TARGET_AARCH64_APPLE_IOS_SIM_RUSTFLAGS",
    ] {
        hash.update(name.as_bytes());
        hash.update(std::env::var(name).unwrap_or_default().as_bytes());
        hash.update([0]);
    }
    let sdk = sdk_tool("xcrun", &strings(&["--sdk", sdk_name, "--show-sdk-path"]))?;
    for identity in [
        run("cargo", &strings(&["-V"]))?,
        run("rustc", &strings(&["-vV"]))?,
        run_swift(
            &strings(&["--sdk", sdk_name, "swiftc", "--version"]),
            &workspace.join("target/skelios"),
        )?,
        sdk.clone(),
        fs::read_to_string(Path::new(&sdk).join("SDKSettings.json")).map_err(|e| e.to_string())?,
        recipe.into(),
    ] {
        hash.update((identity.len() as u64).to_le_bytes());
        hash.update(identity.as_bytes());
    }
    Ok(format!("{:x}", hash.finalize()))
}

fn cache() -> Result<PathBuf> {
    Ok(PathBuf::from(
        std::env::var_os("HOME").ok_or("HOME is absent; supply the machine cache directory")?,
    )
    .join(".cache/exact3/ios-development"))
}

pub(super) struct Building(pub(super) PathBuf);
impl Drop for Building {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn workspace(work: &Path) -> Result<()> {
    let parent = work
        .parent()
        .ok_or("host workspace needs a parent directory")?;
    fs::create_dir_all(parent)
        .and_then(|()| fs::create_dir(work))
        .map_err(|e| format!("cannot create host workspace {}: {e}; repair its parent directory or remove an abandoned workspace", work.display()).into())
}

/// A cache miss announces compilation; a hit never enters the compilation stage.
pub fn prepare(stage: impl FnMut(&str) -> Result<()>) -> Result<PathBuf> {
    prepare_for(false, stage)
}

fn prepare_for(calls: bool, mut stage: impl FnMut(&str) -> Result<()>) -> Result<PathBuf> {
    let identity = || selected_key(calls, |file| fs::read(file));
    let key = identity()?;
    let cache = cache()?;
    fs::create_dir_all(&cache).map_err(|e| e.to_string())?;
    let host = cache.join(&key);
    if host.exists() {
        validate(&host, &key)?;
        return Ok(host);
    }
    if !calls && super::catalogue::declared("cache:apple-resident") {
        return Err(Failure::environment(format!(
            "resident simulator host {key} was not published; rerun the resident_host publisher"
        )));
    }
    let pending = cache.join(format!("{key}.building"));
    fs::create_dir(&pending).map_err(|e| format!("prebuilt host {key} rebuild unavailable: {e}; wait for its builder or remove an abandoned .building entry"))?;
    let _building = Building(pending.clone());
    let work = root().join(format!("target/skelios/host-{key}-{}", std::process::id()));
    workspace(&work)?;
    let _work = Building(work.clone());
    stage("compile")?;
    prebuild_piece(true, true, calls)?;
    let product = app_product_at(
        Options {
            simulator: true,
            development: true,
            reference: false,
        },
        "host",
        false,
        false,
        Some(("host", &work, calls)),
        &root().join("apple/development/app.contract"),
        BuildAction::Link,
    )?;
    for file in ["hello.plan", "hello.sites", "hello.selections"] {
        fs::remove_file(product.bundle.join(file)).map_err(|e| e.to_string())?;
    }
    resident::copy(&product.bundle, &pending.join("Hello.app"))?;
    fs::copy(work.join("link.map"), pending.join("link.map")).map_err(|e| e.to_string())?;
    fs::write(
        pending.join("executable.sha256"),
        digest(&fs::read(&product.executable).map_err(|e| e.to_string())?),
    )
    .map_err(|e| e.to_string())?;
    // A source edit during construction cannot publish an executable under an earlier key.
    if identity()? != key {
        return Err("development host inputs changed during rebuild; retry open ios".into());
    }
    fs::rename(&pending, &host).map_err(|e| e.to_string())?;
    Ok(host)
}

pub(super) fn stamp(session: &str, out: &Path, source: &Path) -> Result<Product> {
    stamp_with(session, out, source, |_| Ok(()))
}
pub(super) fn stamp_with(
    session: &str,
    out: &Path,
    source: &Path,
    mut stage: impl FnMut(&str) -> Result<()>,
) -> Result<Product> {
    let app = source.parent().ok_or("app source needs a directory")?;
    resident::Resident::check(session, app)?;
    let manifest = contract::Manifest::read(app)?;
    let (plan, map) = contract::compile_path_mapped(source)
        .map_err(|e| format!("app compilation refused: {e:?}"))?;
    resident::check_styles(&plan)?;
    crate::recorded_canvas::check_plan(&plan)
        .map_err(|error| Failure::finding(error, &["exact", "open", "ios", "/"]))?;
    let vector_data = exact_vector::bake(&plan)?;
    let bytes = plan.encode();
    let calls = !Interim::app_sources(&bytes)?.is_empty();
    let host = prepare_for(calls, &mut stage)?;
    stage("bundle assembly")?;
    fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let bundle = out.join("Hello.app");
    if bundle.exists() {
        fs::remove_dir_all(&bundle).map_err(|e| e.to_string())?;
    }
    resident::copy(&host.join("Hello.app"), &bundle)?;
    fs::copy(host.join("link.map"), out.join("link.map")).map_err(|e| e.to_string())?;
    let identifier = format!("org.exact.skeleton.{}.development.{session}", manifest.id);
    fs::write(
        bundle.join("Info.plist"),
        plist_with_network(&identifier, &manifest.name, true),
    )
    .map_err(|e| e.to_string())?;
    fs::write(bundle.join("hello.plan"), &bytes).map_err(|e| e.to_string())?;
    fs::write(bundle.join("vectors.bin"), vector_data).map_err(|e| e.to_string())?;
    fs::write(
        bundle.join("hello.sites"),
        map.development_table(&bytes, app)?,
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        bundle.join("hello.selections"),
        map.selection_table(&bytes, app)?,
    )
    .map_err(|e| e.to_string())?;
    if app.join("assets").is_dir() {
        resident::copy(&app.join("assets"), &bundle.join("assets"))?;
    }
    run(
        "/usr/bin/codesign",
        &[
            "--force".into(),
            "--sign".into(),
            "-".into(),
            bundle.display().to_string(),
        ],
    )?;
    let executable = bundle.join("Hello");
    let executable_bytes = fs::metadata(&executable).map_err(|e| e.to_string())?.len();
    let ledger = ledger::of_bundle(&out.join("link.map"), &bundle, &executable)?;
    let bundle_bytes = directory_bytes(&bundle)?;
    let product = Product {
        bundle,
        executable,
        identifier,
        executable_bytes,
        bundle_bytes,
        ledger,
    };
    fs::write(
        out.join("product.json"),
        serde_json::to_vec_pretty(&product).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    Ok(product)
}

fn validate(host: &Path, key: &str) -> Result<()> {
    let expected = fs::read_to_string(host.join("executable.sha256"))
        .map_err(|e| format!("prebuilt host {key}: {e}; remove this cache entry and rebuild"))?;
    let actual = digest(&fs::read(host.join("Hello.app/Hello")).map_err(|e| e.to_string())?);
    if expected != actual {
        return Err(
            format!("prebuilt host {key} is corrupt; remove this cache entry and rebuild").into(),
        );
    }
    Ok(())
}

#[cfg(test)]
#[path = "prebuilt_tests.rs"]
mod tests;
