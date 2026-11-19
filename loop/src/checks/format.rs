//! Added lines are checked for conflict markers and, in Rust packages, pinned formatting.
use crate::process::capture;
use crate::tree::Inputs;
use crate::units::Units;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Instant;

/// Without `--color never`, rustfmt colours its diff whenever `TERM` names a colour terminal, even
/// into a file, and no hunk line then starts with `-` or `+`.
pub(super) const SCRIPT: &str = r#"exec rustfmt "+$0" --color never --edition "$1" --check < "$2""#;

/// Each (file, line, category, fix): added conflict markers and overlapping rustfmt hunks.
/// A file in no local package is not formatted, as `cargo fmt --all` leaves it.
pub(crate) fn refusals(
    root: &Path,
    (base, tree): (&str, &str),
    units: &Units,
    inputs: &Inputs,
    deadline: Option<Instant>,
    work: &crate::work::Work,
    tools: &[(&str, &Path)],
) -> Result<Vec<(String, usize, &'static str, String)>, String> {
    let diff =
        ["git", "diff-tree", "-r", "-p", "-U0", "--no-renames", "--no-color", base, tree, "--"];
    let diff = work.capture(root, &diff, &[], deadline)?;
    let added = additions(&diff)?;
    let mut refusals = Vec::new();
    for (&file, lines) in &added {
        let paired = |prefix| lines.values().any(|line| line.starts_with(prefix));
        if paired("<<<<<<< ") && paired(">>>>>>> ") {
            for (&at, &line) in lines {
                if line == "======="
                    || ["<<<<<<< ", ">>>>>>> ", "||||||| "].iter().any(|p| line.starts_with(p))
                {
                    refusals.push((file.into(), at, "conflict-marker", "resolve the conflict and remove its markers; quote or indent intentional examples".into()));
                }
            }
        }
    }
    let Some(pin) = inputs.get("rust-toolchain.toml") else { return Ok(refusals) };
    let pin: toml::Value = toml::from_str(&String::from_utf8_lossy(pin.bytes()?))
        .map_err(|e| format!("rust-toolchain.toml: {e}"))?;
    let channel = pin.get("toolchain").and_then(|t| t.get("channel")).and_then(|c| c.as_str());
    let channel = channel.ok_or("rust-toolchain.toml: pin [toolchain] channel")?;
    for (file, lines) in
        added.iter().filter(|(file, lines)| file.ends_with(".rs") && !lines.is_empty())
    {
        let added: BTreeSet<_> = lines.keys().copied().collect();
        let Some(package) = units.owner(file).map(|name| &units.packages[name]) else { continue };
        let (edition, path) = (package.edition.as_str(), root.join(file));
        // From the file's directory, rustfmt reads the configuration that applies to it.
        let name = path.file_name().unwrap().to_str().ok_or("non UTF-8 file name")?;
        let args = ["sh", "-c", SCRIPT, channel, edition, name];
        let text = match capture(path.parent().unwrap(), &args, tools, deadline) {
            Ok(text) => text,
            Err(e) if crate::process::stopped(&e) => return Err(e),
            Err(e) => {
                let error = e[e.find("error").unwrap_or(0)..].lines().next().unwrap_or_default();
                let at = e.split("<stdin>:").nth(1).and_then(|r| r.split(':').next()?.parse().ok());
                let fix = match at {
                    Some(_) => format!("rustfmt cannot parse it: {error}"),
                    None => format!("rustfmt +{channel} did not run: {error}; run `rustup toolchain install {channel} --component rustfmt`"),
                };
                refusals.push((
                    (*file).into(),
                    at.unwrap_or(*added.first().unwrap()),
                    "rustfmt",
                    fix,
                ));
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
                refusals.push(((*file).into(), line, "rustfmt", fix.clone()));
            }
        }
    }
    Ok(refusals)
}

fn additions(diff: &str) -> Result<BTreeMap<&str, BTreeMap<usize, &str>>, String> {
    let (mut added, mut file, mut at) = (BTreeMap::<_, BTreeMap<_, _>>::new(), None, 0);
    for line in diff.lines() {
        if line.starts_with("diff --git ") {
            file = None;
        } else if let Some(raw) = line.strip_prefix("+++ ").filter(|_| file.is_none()) {
            file = if raw == "/dev/null" {
                None
            } else {
                Some(
                    raw.strip_prefix("b/")
                        .ok_or_else(|| format!("{raw}: use a plain path"))?
                        .trim_end_matches('\t'),
                )
            };
        } else if let Some(hunk) = line.strip_prefix("@@ -") {
            let new = hunk.split(' ').nth(1).unwrap_or_default().trim_start_matches('+');
            at = new
                .split(',')
                .next()
                .unwrap_or_default()
                .parse()
                .map_err(|_| "invalid added-line hunk")?;
        } else if let (Some(name), Some(text)) = (file, line.strip_prefix('+')) {
            added.entry(name).or_default().insert(at, text);
            at += 1;
        }
    }
    Ok(added)
}
