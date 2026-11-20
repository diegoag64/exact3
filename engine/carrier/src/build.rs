//! The carrier built from an app's data crate: a generated `main` over [`crate::serve`],
//! compiled against this tree, and kept by the digest of its inputs, so that a second
//! session of an unchanged app starts it without building.
use std::path::{Path, PathBuf};
use std::process::Command;

/// What every refusal here says to do.
const FIX: &str = "an app's sources are answered by its data crate: a Cargo package at `data/` whose library has one `impl DataSource for <unit struct>`";

/// The carrier of the app at `app`, built from `<app>/data` if no build of these inputs is
/// kept under `<app>/.exact/carrier`. Building is long work: a first build compiles the
/// runner the crate is written against.
pub fn built(app: &Path) -> Result<PathBuf, String> {
    build(app, false)
}

/// Build the worker selected by a plan that declares Canvas 2D surfaces.
pub fn built_drawing(app: &Path) -> Result<PathBuf, String> {
    build(app, true)
}

fn build(app: &Path, drawing: bool) -> Result<PathBuf, String> {
    let (data, package, source) = drawing_module(app)?;
    let toolchain = std::env::current_exe().and_then(std::fs::metadata);
    let toolchain = toolchain.map_err(|e| format!("the session's own executable: {e}"))?;
    let mut digest = files(&data, 0, &data);
    digest = fnv(
        digest,
        format!("{:?}{:?}", toolchain.len(), toolchain.modified().ok()).as_bytes(),
    );
    let root = app.join(if drawing {
        ".exact/drawing"
    } else {
        ".exact/carrier"
    });
    let dir = root.join(format!("{digest:016x}"));
    let exe = dir.join("carrier");
    if exe.is_file() {
        return Ok(exe);
    }
    let tree = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let tree = tree.canonicalize().map_err(|e| e.to_string())?;
    let write = |name: &str, text: &str| {
        std::fs::write(dir.join(name), text)
            .map_err(|e| format!("{}: {e}", dir.join(name).display()))
    };
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let root_manifest =
        std::fs::read_to_string(tree.join("Cargo.toml")).map_err(|e| e.to_string())?;
    let carrier = tree.join("engine/carrier");
    let (data_path, carrier_path) = (data.display(), carrier.display());
    write(
        "Cargo.toml",
        &format!(
            "[package]\nname = \"exact-carrier\"\nversion = \"0.0.0\"\nedition = \"2021\"\npublish = false\n\n\
             [[bin]]\nname = \"exact-carrier\"\npath = \"main.rs\"\n\n\
             [dependencies]\napp-data = {{ path = \"{data_path}\", package = \"{package}\" }}\n\
             exact-engine-carrier = {{ path = \"{carrier_path}\" }}\n\n[workspace]\n\n{}",
            patches(&root_manifest, &tree)?
        ),
    )?;
    let serve = if drawing { "serve_drawing" } else { "serve" };
    write(
        "main.rs",
        &format!("fn main() {{\n    exact_engine_carrier::{serve}(app_data::{source});\n}}\n"),
    )?;
    for kept in ["Cargo.lock", "rust-toolchain.toml"] {
        write(
            kept,
            &std::fs::read_to_string(tree.join(kept)).map_err(|e| e.to_string())?,
        )?;
    }
    let target = root.join("target");
    let mut cargo = Command::new("cargo");
    cargo.args(["build", "--offline", "--quiet"]);
    if drawing {
        cargo.args(["--config", "build.rustflags=['--cfg','exact_canvas_draw']"]);
    }
    let output = cargo
        .arg("--manifest-path")
        .arg(dir.join("Cargo.toml"))
        .arg("--target-dir")
        .arg(&target)
        .env_remove("CARGO_TARGET_DIR")
        .env_remove("RUSTUP_TOOLCHAIN")
        .output()
        .map_err(|e| format!("cargo did not run: {e}"))?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        let tail: Vec<&str> = said.lines().rev().take(20).collect();
        let tail: Vec<&str> = tail.into_iter().rev().collect();
        return Err(format!(
            "the data crate did not build:\n{}",
            tail.join("\n")
        ));
    }
    // A copy, renamed into place, so that a later build never rewrites a running carrier.
    let fresh = dir.join("carrier.new");
    std::fs::copy(target.join("debug/exact-carrier"), &fresh).map_err(|e| e.to_string())?;
    std::fs::rename(&fresh, &exe).map_err(|e| e.to_string())?;
    Ok(exe)
}

/// Locate the unit data source that the generated carrier owns.
pub fn drawing_module(app: &Path) -> Result<(PathBuf, String, String), String> {
    let data = app.join("data");
    let manifest = std::fs::read_to_string(data.join("Cargo.toml"))
        .map_err(|e| format!("{}: {e}; {FIX}", data.join("Cargo.toml").display()))?;
    let data = data.canonicalize().map_err(|e| e.to_string())?;
    let package = package(&manifest).ok_or(format!("data/Cargo.toml names no package; {FIX}"))?;
    let lib = std::fs::read_to_string(data.join("src/lib.rs")).unwrap_or_default();
    let source = source(&lib)?;
    Ok((data, package, source))
}

/// The package a manifest names.
fn package(manifest: &str) -> Option<String> {
    let section = manifest.split("[package]").nth(1)?;
    let section = section.split("\n[").next()?;
    let line = section
        .lines()
        .find(|l| l.trim_start().starts_with("name"))?;
    let name = line.split('"').nth(1)?;
    Some(name.to_string())
}

/// The one unit struct the crate's library implements `DataSource` for.
fn source(lib: &str) -> Result<String, String> {
    let named: Vec<&str> = lib
        .lines()
        .filter_map(|l| l.trim_start().strip_prefix("impl DataSource for "))
        .filter_map(|rest| rest.split([' ', '{']).next())
        .collect();
    match named.as_slice() {
        [one] => Ok(one.to_string()),
        _ => Err(format!(
            "data/src/lib.rs implements DataSource {} times, not once; {FIX}",
            named.len()
        )),
    }
}

/// The tree's `[patch.crates-io]` section, its paths made absolute, so that the carrier
/// compiles the crates the session did.
pub fn patches(manifest: &str, tree: &Path) -> Result<String, String> {
    let header = "[patch.crates-io]";
    let found = manifest.matches(header).count();
    if found != 1 {
        return Err(format!(
            "the tree's Cargo.toml has {found} `{header}` sections, not one"
        ));
    }
    let section = manifest.split(header).nth(1).unwrap_or_default();
    let section = section.split("\n[").next().unwrap_or_default();
    let tree = format!("path = \"{}/", tree.display());
    Ok(format!("{header}{}\n", section.replace("path = \"", &tree)))
}

/// FNV-1a over every file under `dir` but build output, by path in order, continued from
/// `from`.
fn files(dir: &Path, from: u64, root: &Path) -> u64 {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .collect();
    entries.sort();
    entries.into_iter().fold(from, |digest, path| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if name == "target" || name.starts_with('.') {
            return digest;
        }
        let relative = path.strip_prefix(root).unwrap_or(&path);
        let digest = fnv(digest, relative.as_os_str().as_encoded_bytes());
        match path.is_dir() {
            true => files(&path, digest, root),
            false => fnv(digest, &std::fs::read(&path).unwrap_or_default()),
        }
    })
}

fn fnv(from: u64, bytes: &[u8]) -> u64 {
    let start = if from == 0 {
        0xcbf2_9ce4_8422_2325
    } else {
        from
    };
    bytes
        .iter()
        .fold(start, |h, b| (h ^ *b as u64).wrapping_mul(0x0100_0000_01b3))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_source_is_the_one_implementation() {
        assert_eq!(
            source("pub struct A;\nimpl DataSource for A {\n}").unwrap(),
            "A"
        );
        let two = "impl DataSource for A {}\nimpl DataSource for B {}";
        assert!(source(two).unwrap_err().contains("2 times"));
        assert!(source("").unwrap_err().contains("0 times"));
    }

    #[test]
    fn the_package_is_named_in_its_section() {
        let manifest = "[package]\nname = \"caltrain-data\"\n\n[lib]\nname = \"caltrain_data\"\n";
        assert_eq!(package(manifest).as_deref(), Some("caltrain-data"));
    }

    #[test]
    fn patches_are_the_one_section_made_absolute() {
        let manifest =
            "[a]\n[patch.crates-io]\ntaffy = { path = \"vendor/taffy\" }\n\n[profile.release]\n";
        let made = patches(manifest, Path::new("/t")).unwrap();
        assert_eq!(
            made,
            "[patch.crates-io]\ntaffy = { path = \"/t/vendor/taffy\" }\n\n"
        );
        assert!(patches("[a]\n", Path::new("/t")).is_err());
    }
}
