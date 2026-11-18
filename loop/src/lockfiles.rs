//! Cargo judges freshness without downloading sources or writing a lock.
use std::{collections::BTreeSet, fs, path::Path, process::Command};

pub(crate) fn input(path: &str) -> bool {
    matches!(path.rsplit('/').next(), Some("Cargo.toml" | "Cargo.lock"))
}

/// One inventory and exactly N Cargo checks for N locks beside manifests.
/// Source size and retained build products add no Cargo checks.
pub fn check(root: &Path) -> Result<serde_json::Value, String> {
    check_runs(root, 1)
}

pub(crate) fn check_runs(root: &Path, repetitions: usize) -> Result<serde_json::Value, String> {
    let listing = command("git", root)
        .args([
            "ls-files",
            "--cached",
            "--others",
            "--exclude-standard",
            "-z",
            "--",
            ":(glob)**/Cargo.lock",
        ])
        .output()
        .map_err(|e| e.to_string())?;
    if !listing.status.success() {
        return Err("git ls-files failed; run the lock check in a repository".into());
    }
    let listing = String::from_utf8(listing.stdout).map_err(|e| e.to_string())?;
    let paths: BTreeSet<_> = listing.split('\0').filter(|p| !p.is_empty()).collect();
    let mut locks = Vec::new();
    #[cfg(any(test, debug_assertions))]
    let mut cargo_checks = 0;
    let mut failures = Vec::new();
    for lock in paths.iter().filter(|p| p.rsplit('/').next() == Some("Cargo.lock")) {
        let manifest = format!("{}toml", lock.trim_end_matches("lock"));
        if !root.join(&manifest).is_file() || !root.join(lock).is_file() {
            continue;
        }
        let before = fs::read(root.join(lock)).map_err(|e| e.to_string())?;
        let args = ["tree", "--locked", "--offline", "--depth", "0", "--manifest-path", &manifest];
        let mut output = None;
        for _ in 0..repetitions {
            output = Some(command("cargo", root).args(args).output());
            #[cfg(any(test, debug_assertions))]
            {
                cargo_checks += 1;
            }
        }
        let output = output.expect("at least one Cargo check");
        locks.push(*lock);
        let reason = match output {
            Ok(output) if output.status.success() => None,
            Ok(output) => Some(String::from_utf8_lossy(&output.stderr).replace(
                root.canonicalize().map_err(|e| e.to_string())?.to_string_lossy().as_ref(),
                ".",
            )),
            Err(e) => Some(e.to_string()),
        };
        let unchanged = fs::read(root.join(lock)).map_err(|e| e.to_string())? == before;
        if let Some(reason) = reason
            .or_else(|| (!unchanged).then(|| "Cargo changed the lock despite --locked".into()))
        {
            let quote = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
            failures.push(serde_json::json!({"lock": lock, "reason": reason,
                "command": format!("cargo tree --locked --offline --depth 0 --manifest-path {}", quote(&manifest)),
                "fix": format!("cargo update --workspace --offline --manifest-path {}", quote(&manifest))}));
        }
    }
    let report = serde_json::json!({"passed": failures.is_empty(), "locks_found": locks.len(),
        "locks": locks, "failures": failures});
    #[cfg(any(test, debug_assertions))]
    let report = {
        let mut report = report;
        report["cargo_checks"] = cargo_checks.into();
        report
    };
    Ok(report)
}

fn command(program: &str, root: &Path) -> Command {
    let mut command = Command::new(program);
    command.current_dir(root);
    #[cfg(test)]
    crate::test_environment::prepare(&mut command);
    command
}
