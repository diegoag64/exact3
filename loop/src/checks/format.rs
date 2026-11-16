//! In the Rust files a change touches, the pinned rustfmt refuses a hunk that overlaps
//! a line the change adds. Drift on other lines is left to the hourly whole-tree check.
use crate::process::capture;
use crate::tree::Inputs;
use crate::units::Units;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Instant;

/// Each (file, line, fix): the first line of every run of added lines rustfmt would change.
/// A file in no local package is not formatted, as `cargo fmt --all` leaves it.
pub(crate) fn refusals(
    root: &Path,
    (base, tree): (&str, &str),
    units: &Units,
    inputs: &Inputs,
    deadline: Option<Instant>,
) -> Result<Vec<(String, usize, String)>, String> {
    let Some(pin) = inputs.get("rust-toolchain.toml") else { return Ok(Vec::new()) };
    let pin: toml::Value = toml::from_str(&String::from_utf8_lossy(&pin.bytes))
        .map_err(|e| format!("rust-toolchain.toml: {e}"))?;
    let channel = pin.get("toolchain").and_then(|t| t.get("channel")).and_then(|c| c.as_str());
    let channel = channel.ok_or("rust-toolchain.toml: pin [toolchain] channel")?;
    let diff = ["diff-tree", "-r", "-p", "-U0", "--no-renames", "--no-color", base, tree];
    let diff = capture(root, &[&["git"][..], &diff, &["--", "*.rs"]].concat(), &[], deadline)?;
    let (mut added, mut file) = (BTreeMap::<String, BTreeSet<usize>>::new(), None);
    for line in diff.lines() {
        if line.starts_with("diff --git ") {
            file = None;
        } else if let Some(raw) = line.strip_prefix("+++ ").filter(|_| file.is_none()) {
            let name = raw.strip_prefix("b/").ok_or_else(|| format!("{raw}: use a plain path"));
            file = Some((raw != "/dev/null").then_some(name).transpose()?);
        } else if let (Some(Some(name)), Some(hunk)) = (file, line.strip_prefix("@@ -")) {
            let new = hunk.split(' ').nth(1).unwrap_or_default().trim_start_matches('+');
            let (start, count) = new.split_once(',').unwrap_or((new, "1"));
            let (start, count) = (start.parse().unwrap_or(0), count.parse().unwrap_or(0));
            added.entry(name.into()).or_default().extend(start..start + count);
        }
    }
    let mut refusals = Vec::new();
    for (file, added) in added.iter().filter(|(_, lines)| !lines.is_empty()) {
        let Some(package) = units.owner(file).map(|name| &units.packages[name]) else { continue };
        let (edition, path) = (package.edition.as_str(), root.join(file));
        // From the file's directory, rustfmt reads the configuration that applies to it.
        let script = r#"exec rustfmt "+$0" --edition "$1" --check < "$2""#;
        let name = path.file_name().unwrap().to_str().ok_or("non UTF-8 file name")?;
        let args = ["sh", "-c", script, channel, edition, name];
        let text = match capture(path.parent().unwrap(), &args, &[], deadline) {
            Ok(text) => text,
            Err(e) if e.starts_with("budget-exceeded") || e.starts_with("interrupted") => {
                return Err(e)
            }
            Err(e) => {
                let error = e[e.find("error").unwrap_or(0)..].lines().next().unwrap_or_default();
                let at = e.split("<stdin>:").nth(1).and_then(|r| r.split(':').next()?.parse().ok());
                let fix = match at {
                    Some(_) => format!("rustfmt cannot parse it: {error}"),
                    None => format!("rustfmt +{channel} did not run: {error}; run `rustup toolchain install {channel} --component rustfmt`"),
                };
                refusals.push((file.clone(), at.unwrap_or(*added.first().unwrap()), fix));
                continue;
            }
        };
        // Old line numbers of the hunks: a removed line, or both neighbours of an insertion.
        let (mut changed, mut at, mut removed) = (BTreeSet::new(), 0usize, false);
        for line in text.lines() {
            if let Some(start) = line.strip_prefix("Diff in <stdin>:") {
                (at, removed) = (start.trim_end_matches(':').parse().unwrap_or(0), false);
            } else if line.starts_with('-') {
                (_, at, removed) = (changed.insert(at), at + 1, true);
            } else if line.starts_with('+') {
                if !removed {
                    changed.extend([at.saturating_sub(1), at]);
                }
            } else {
                (at, removed) = (at + 1, false);
            }
        }
        let fix =
            format!("rustfmt changes it; run `rustfmt +{channel} --edition {edition} {file}`");
        for &line in added.intersection(&changed) {
            if !(added.contains(&(line - 1)) && changed.contains(&(line - 1))) {
                refusals.push((file.clone(), line, fix.clone()));
            }
        }
    }
    Ok(refusals)
}
