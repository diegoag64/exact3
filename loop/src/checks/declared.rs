//! Inputs a package reads from outside its directory must be declared in the
//! paths of a unit naming it: build scripts, static includes and `#[path]`.
use crate::tree::Inputs;
use crate::under;
use crate::units::Units;
use regex::Regex;
use std::path::{Component, Path, PathBuf};

/// Rust inputs outside a package that no unit of the package declares:
/// static includes, `#[path]` modules and build scripts.
pub(crate) fn undeclared(units: &Units, inputs: &Inputs) -> Vec<(String, usize, String)> {
    let include = Regex::new(
        r##"(?:include(?:_str|_bytes)?!\s*\(\s*(?:r#*)?"([^"]+)"|#\s*\[\s*path\s*=\s*"([^"]+)"\s*\]|include(?:_str|_bytes)?!\s*\(\s*concat!\s*\(\s*env!\s*\(\s*"CARGO_MANIFEST_DIR"\s*\)\s*,\s*"([^"]*)"\s*\))"##,
    )
    .unwrap();
    let mut findings = Vec::new();
    for (name, package) in &units.packages {
        let declared = units.inputs.get(name);
        let build_script =
            package.targets.iter().any(|t| t.kind.iter().any(|k| k == "custom-build"));
        if package.member
            && build_script
            && declared.is_none_or(|d| !d.iter().any(|p| p == "." || !under(p, &package.directory)))
        {
            let script = package
                .targets
                .iter()
                .find(|t| t.kind.iter().any(|k| k == "custom-build"))
                .map_or(format!("{}/build.rs", package.directory), |t| t.src_path.clone());
            findings.push((script, 1, format!(
                "the build script's inputs are undeclared; add paths (its outside inputs, or [\".\"]) to a unit with package = {name:?}"
            )));
        }
    }
    for (file, input) in inputs.iter().filter(|(f, _)| f.ends_with(".rs")) {
        let Some(package) = units.owner(file) else {
            continue;
        };
        if !units.packages[package].member || input.link.is_some() {
            continue;
        }
        let text = String::from_utf8_lossy(&input.bytes);
        if !text.contains("include") && !text.contains("path") {
            continue;
        }
        for capture in include.captures_iter(&text) {
            let number =
                text[..capture.get(0).unwrap().start()].bytes().filter(|b| *b == b'\n').count();
            let target = match (capture.get(1).or(capture.get(2)), capture.get(3)) {
                (Some(relative), _) => Path::new(file).parent().unwrap().join(relative.as_str()),
                (None, Some(suffix)) => Path::new(&units.packages[package].directory)
                    .join(suffix.as_str().trim_start_matches('/')),
                _ => continue,
            };
            let Some(target) = normalize(&target) else {
                findings.push((
                    file.clone(),
                    number + 1,
                    "a Rust input escapes the repository; move it into the tree".into(),
                ));
                continue;
            };
            let inside = units.owner(&target) == Some(package);
            let declared = units
                .inputs
                .get(package)
                .is_some_and(|d| d.iter().any(|p| p == "." || under(&target, p)));
            if !inside && !declared {
                findings.push((file.clone(), number + 1, format!(
                        "{target} is outside package {package}; add it to the paths of a unit with package = {package:?}"
                    )));
            }
        }
    }
    findings
}

fn normalize(path: &Path) -> Option<String> {
    let mut normalized = PathBuf::new();
    for part in path.components() {
        match part {
            Component::Normal(p) => normalized.push(p),
            Component::CurDir => {}
            Component::ParentDir if normalized.pop() => {}
            _ => return None,
        }
    }
    Some(normalized.to_string_lossy().into_owned())
}
