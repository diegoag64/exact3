use crate::activity::compile_activity;
use crate::ledger::Ledger;
use crate::sdk::{run, Sdk, RUST_TARGET};
use crate::{verify, Product, Result, Sizes, LIBRARY, PAGE, PLAN};
use std::{
    fs,
    path::{Component, Path, PathBuf},
};

const DEVELOPMENT_PASSWORD: &str = "exact-android-development";

pub(crate) fn build(product: Product, directory: &Path) -> Result<Sizes> {
    let workspace = crate::workspace()?;
    let directory = output_directory(&workspace, directory)?;
    let sdk = Sdk::resolve(&workspace)?;
    let ceiling = Ledger::read(include_str!("../../ledger.toml"))?.ceiling(product);
    io(fs::create_dir_all(&directory), "create APK build directory")?;
    let stage = io(
        tempfile::tempdir_in(&directory),
        "create APK staging directory",
    )?;
    let stage = stage.path();
    compile_activity(&sdk, stage, product)?;
    let mut files = vec!["classes.dex"];
    if matches!(product, Product::Hello) {
        prepare_hello(&workspace, &sdk, stage)?;
        files.extend([LIBRARY, PLAN]);
    }
    let unsigned = stage.join("unsigned.apk");
    let aligned = stage.join("aligned.apk");
    let signed = stage.join("signed.apk");
    run(
        sdk.command(&sdk.zip)
            .current_dir(stage)
            .args(["-q", "-0", "-X"])
            .arg(&unsigned)
            .args(files),
        "store dex, native library and plan in the APK",
    )?;
    run(
        sdk.command(&sdk.zipalign)
            .args(["-P", "16", "4"])
            .arg(&unsigned)
            .arg(&aligned),
        "align APK",
    )?;
    let key = stage.join("development.p12");
    development_key(&sdk, &key)?;
    run(
        sdk.command(&sdk.apksigner)
            .args(["sign", "--ks"])
            .arg(&key)
            .args([
                "--ks-pass",
                &format!("pass:{DEVELOPMENT_PASSWORD}"),
                "--v1-signing-enabled",
                "false",
                "--v4-signing-enabled",
                "false",
                "--out",
            ])
            .arg(&signed)
            .arg(&aligned),
        "sign APK with the local development key",
    )?;
    let sizes = verify::verify_apk(&sdk, &signed, product, ceiling)?;
    io(
        fs::rename(signed, directory.join(product.apk_name())),
        "publish verified APK",
    )?;
    Ok(sizes)
}

fn output_directory(workspace: &Path, directory: &Path) -> Result<PathBuf> {
    if directory.as_os_str().as_encoded_bytes().starts_with(b"-") {
        return Err(format!(
            "unsupported option {:?} in the APK build directory position; use a directory path",
            directory
        ));
    }
    let absolute = io(
        std::path::absolute(directory),
        "resolve APK build directory",
    )?;
    let mut resolved = PathBuf::new();
    for component in absolute.components() {
        if component == Component::ParentDir {
            resolved.pop();
            continue;
        }
        resolved.push(component);
        match resolved.symlink_metadata() {
            Ok(_) => resolved = io(resolved.canonicalize(), "resolve APK build directory")?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("resolve APK build directory: {error}")),
        }
    }
    if resolved.starts_with(workspace) && !resolved.starts_with(workspace.join("target")) {
        return Err(format!(
            "APK build directory {} is inside the checkout; use target/ or a directory outside the checkout",
            resolved.display()
        ));
    }
    Ok(resolved)
}

fn prepare_hello(workspace: &Path, sdk: &Sdk, stage: &Path) -> Result<()> {
    let cargo = || {
        let mut command = sdk.command(&sdk.cargo);
        command
            .current_dir(workspace)
            .env("RUSTUP_TOOLCHAIN", &sdk.rust_channel);
        command
    };
    let artifacts = run(
        cargo()
            .env("CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER", &sdk.clang)
            .args([
                "rustc",
                "--message-format=json",
                "--locked",
                "--release",
                "--config",
                "profile.release.opt-level=\"z\"",
                "--config",
                "profile.release.lto=\"fat\"",
                "--target",
                RUST_TARGET,
                "-p",
                "exact-android-session",
                "--example",
                "hello_android",
                "--",
                "-C",
                "strip=none",
                "-C",
            ])
            .arg(format!(
                "link-arg=-Wl,--gc-sections,--pack-dyn-relocs=android+relr,-z,max-page-size={PAGE}"
            )),
        "link the Hello release cdylib",
    )?;
    let linked = hello_artifact(workspace, &artifacts)?;
    let symbols = run(
        sdk.command(&sdk.nm)
            .args(["--defined-only", "--demangle"])
            .arg(&linked),
        "read linked symbols before stripping",
    )?;
    verify::no_driver(&symbols)?;
    let library = stage.join(LIBRARY);
    io(
        fs::create_dir_all(library.parent().unwrap()),
        "create native library directory",
    )?;
    run(
        sdk.command(&sdk.strip)
            .args(["--strip-all", "-o"])
            .arg(&library)
            .arg(&linked),
        "strip the Hello release cdylib",
    )?;
    let exports = run(
        sdk.command(&sdk.nm)
            .args(["--dynamic", "--defined-only", "--format=posix"])
            .arg(&library),
        "read stripped release exports",
    )?;
    verify::exports(&exports)?;
    let plan = stage.join(PLAN);
    io(
        fs::create_dir_all(plan.parent().unwrap()),
        "create APK assets directory",
    )?;
    run(
        cargo()
            .args([
                "run",
                "--locked",
                "-p",
                "contract",
                "--bin",
                "contract",
                "--",
                "build",
                "apps/hello/app.contract",
                "--target",
                "android",
                "-o",
            ])
            .arg(&plan),
        "compile the Hello release plan",
    )?;
    Ok(())
}

pub(crate) fn hello_artifact(workspace: &Path, messages: &str) -> Result<PathBuf> {
    let manifest = workspace.join("android/session/Cargo.toml");
    let mut paths = Vec::new();
    for line in messages.lines() {
        let message: serde_json::Value = serde_json::from_str(line)
            .map_err(|error| format!("read Cargo's Hello artifact messages: {error}"))?;
        if message["reason"] != "compiler-artifact"
            || message["target"]["name"] != "hello_android"
            || message["manifest_path"].as_str().map(Path::new) != Some(&manifest)
        {
            continue;
        }
        paths.extend(
            message["filenames"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|file| file.as_str().map(Path::new))
                .filter(|file| {
                    file.is_absolute() && file.file_name() == Some("libhello_android.so".as_ref())
                })
                .map(Path::to_path_buf),
        );
    }
    match paths.as_slice() {
        [library] => Ok(library.clone()),
        _ => Err("Cargo did not report exactly one Hello cdylib; build the hello_android example for Android".into()),
    }
}

fn development_key(sdk: &Sdk, key: &Path) -> Result<()> {
    run(
        sdk.command(&sdk.keytool)
            .arg("-genkeypair")
            .arg("-keystore")
            .arg(key)
            .args([
                "-storepass",
                DEVELOPMENT_PASSWORD,
                "-alias",
                "development",
                "-keyalg",
                "RSA",
                "-validity",
                "365",
                "-dname",
                "CN=Exact Android Development",
            ]),
        "create local development key",
    )?;
    Ok(())
}

pub(crate) fn io<T>(result: std::io::Result<T>, step: &str) -> Result<T> {
    result.map_err(|error| format!("{step}: {error}"))
}
