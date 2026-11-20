use super::*;
use std::os::fd::AsRawFd;

const SKELIOS: &str = "target/skelios";

pub(super) fn target(simulator: bool) -> &'static str {
    if simulator {
        "aarch64-apple-ios-sim"
    } else {
        "aarch64-apple-ios"
    }
}

fn names(simulator: bool) -> (&'static str, &'static str, &'static str) {
    if simulator {
        ("simulator", "iphonesimulator", "cache:apple-simulator")
    } else {
        ("device", "iphoneos", "cache:apple-device")
    }
}

pub(super) fn declared(name: &str) -> bool {
    std::env::var("EXACT_HOURLY_PREBUILT")
        .is_ok_and(|names| names.split_whitespace().any(|candidate| candidate == name))
}

fn input_key(simulator: bool) -> Result<String> {
    prebuilt::input_key(
        &[
            "exact-apple-tool",
            "exact-apple-session",
            "exact-apple-inputs",
            "exact-apple-transport",
            "exact-apple-images",
            "exact-apple-image-reports",
            "exact-apple-vectors",
        ],
        names(simulator).1,
        target(simulator),
        |path| fs::read(path),
    )
    .map(|identity| identity.key)
}

fn directory(simulator: bool, key: &str) -> PathBuf {
    root()
        .join(SKELIOS)
        .join("published")
        .join(names(simulator).0)
        .join(key)
}

fn verify(directory: &Path, simulator: bool, expected: &str) -> Result<()> {
    if fs::read_to_string(directory.join("stamp")).as_deref().ok() == Some(expected) {
        return Ok(());
    }
    let platform = names(simulator).0;
    Err(Failure::environment(format!(
        "{platform} catalogue for inputs {expected} was not published or has a stale stamp; run exact-apple-tool prebuild {platform}"
    )))
}

/// Under the hourly tier a catalogue is read by a unit that declares it and by its own
/// publisher, which checks what it has just published.
fn reads(publishes: Option<&str>, declared: bool, resource: &str) -> bool {
    declared || publishes.is_none_or(|name| name == resource)
}

pub(super) fn read(simulator: bool) -> Result<PathBuf> {
    let (platform, _, resource) = names(simulator);
    let publishes = std::env::var("EXACT_HOURLY_PUBLISHES").ok();
    if !reads(publishes.as_deref(), declared(resource), resource) {
        return Err(Failure::environment(format!(
            "{platform} catalogue reader has no {resource} prerequisite; declare it in prebuilt"
        )));
    }
    let key = input_key(simulator)?;
    let path = directory(simulator, &key);
    verify(&path, simulator, &key)?;
    Ok(path)
}

pub(super) fn prepare(simulator: bool) -> Result<()> {
    let (platform, _, resource) = names(simulator);
    if declared(resource) {
        return read(simulator).map(drop);
    }
    if std::env::var("EXACT_HOURLY_PUBLISHES").is_ok_and(|name| name != resource) {
        return read(simulator).map(drop);
    }
    let key = input_key(simulator)?;
    let path = directory(simulator, &key);
    let parent = path.parent().unwrap();
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(parent.join("publish.lock"))
        .map_err(|e| e.to_string())?;
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX) } != 0 {
        return Err(format!(
            "cannot lock {platform} catalogue publication: {}",
            std::io::Error::last_os_error()
        )
        .into());
    }
    if path.exists() {
        return verify(&path, simulator, &key);
    }
    let pending = path.with_extension(format!("building-{}", std::process::id()));
    fs::create_dir(&pending).map_err(|e| e.to_string())?;
    let _cleanup = prebuilt::Building(pending.clone());
    for archive in super::prebuild_piece(simulator)? {
        let relative = archive
            .strip_prefix(root().join(SKELIOS))
            .map_err(|e| e.to_string())?;
        let copy = pending.join(relative);
        fs::create_dir_all(copy.parent().unwrap()).map_err(|e| e.to_string())?;
        fs::copy(&archive, copy).map_err(|e| format!("snapshot {}: {e}", relative.display()))?;
    }
    if input_key(simulator)? != key {
        return Err(format!(
            "{platform} catalogue inputs changed during preparation; rerun its publisher"
        )
        .into());
    }
    fs::write(pending.join("stamp"), &key).map_err(|e| e.to_string())?;
    fs::rename(&pending, path).map_err(|e| e.to_string())?;
    Ok(())
}

pub(super) fn compile(args: &[String]) -> Result<PathBuf> {
    run("cargo", args)?;
    archive_path(args)
}

pub(super) fn compile_resident(args: &mut Vec<String>) -> Result<bool> {
    let archive = archive_path(args)?;
    args.push("--message-format=json".into());
    let matches = |message: &serde_json::Value| {
        message["reason"] == "compiler-artifact"
            && message["filenames"].as_array().is_some_and(|names| {
                names
                    .iter()
                    .any(|name| name.as_str().map(Path::new) == Some(&archive))
            })
    };
    run("cargo", args)?
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .find(matches)
        .and_then(|message| message["fresh"].as_bool())
        .ok_or_else(|| {
            "Cargo did not report the selected resident archive; rebuild the iOS catalogue".into()
        })
}

fn archive_path(args: &[String]) -> Result<PathBuf> {
    let flag = |name| {
        args.windows(2)
            .find(|pair| pair[0] == name)
            .map(|pair| pair[1].as_str())
    };
    let package = flag("-p")
        .ok_or("archive recipe lacks its package")?
        .replace('-', "_");
    let directory = flag("--target-dir").ok_or("archive recipe lacks its directory")?;
    let target = flag("--target").ok_or("archive recipe lacks its target")?;
    Ok(root()
        .join(directory)
        .join(target)
        .join("release")
        .join(format!("lib{package}.a")))
}

#[cfg(test)]
#[path = "catalogue_tests.rs"]
mod tests;
