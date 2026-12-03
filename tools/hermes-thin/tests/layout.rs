//! Offline regression checks for `js/hermes-sys/build.rs` target layout resolution,
//! missing-archive refusals, and Linux hourly unit `requires` probes (LLP 1198 D5).

#[allow(dead_code)]
#[path = "../../../js/hermes-sys/build.rs"]
mod hermes_sys_build;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static SEQ: AtomicU64 = AtomicU64::new(0);

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("canonical repo root")
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = repo_root()
            .join("target")
            .join("hermes-thin-layout-tests")
            .join(format!("{name}-{}-{id}", std::process::id()));
        fs::create_dir_all(&dir).expect("create test scratch");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_exec(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create parent");
    }
    fs::write(path, content).expect("write executable");
    let mut perms = fs::metadata(path).expect("stat").permissions();
    perms.set_mode(0o755);
    fs::set_permissions(path, perms).expect("chmod +x");
}

#[test]
fn seeded_build_rs_missing_archive_and_target_layout_refusals() {
    // Target tag preservation (including android-arm64) and recipe hint gating.
    assert_eq!(
        hermes_sys_build::target_tag("linux", "x86_64", ""),
        "linux-x86_64"
    );
    assert_eq!(
        hermes_sys_build::target_tag("linux", "aarch64", ""),
        "linux-aarch64"
    );
    assert_eq!(
        hermes_sys_build::target_tag("macos", "aarch64", ""),
        "macos-arm64"
    );
    assert_eq!(
        hermes_sys_build::target_tag("ios", "aarch64", ""),
        "ios-arm64"
    );
    assert_eq!(
        hermes_sys_build::target_tag("ios", "aarch64", "sim"),
        "ios-sim-arm64"
    );
    assert_eq!(
        hermes_sys_build::target_tag("android", "aarch64", ""),
        "android-arm64"
    );

    assert!(hermes_sys_build::build_hint("linux-x86_64", "os-nointl")
        .contains("tools/hermes-thin/build.sh --target linux-x86_64 --profile os-nointl"));
    assert!(
        !hermes_sys_build::build_hint("android-arm64", "os-nointl").contains("build.sh"),
        "unsupported android-arm64 must not recommend a build.sh invocation the recipe rejects"
    );

    let scratch = Scratch::new("build-rs");
    let root = scratch.path().join("cache");
    let variant = root.join("linux-x86_64-os-nointl");
    fs::create_dir_all(root.join("include")).unwrap();
    fs::create_dir_all(&variant).unwrap();
    for file in [
        "libhermesvmlean_a.a",
        "libjsi.a",
        "libboost_context.a",
        "hermesc",
    ] {
        fs::write(variant.join(file), "stub").unwrap();
    }

    // Resolves variant-specific hermesc when present (even with no shared bin/hermesc).
    let ok = hermes_sys_build::resolve_layout(
        "linux",
        "x86_64",
        "",
        "os-nointl",
        Some(root.to_str().unwrap()),
        None,
    )
    .expect("complete variant layout");
    assert_eq!(ok.hermesc, variant.join("hermesc"));

    // Prefers variant-specific hermesc over shared bin/hermesc when both exist.
    fs::create_dir_all(root.join("bin")).unwrap();
    fs::write(root.join("bin/hermesc"), "shared").unwrap();
    let ok_both = hermes_sys_build::resolve_layout(
        "linux",
        "x86_64",
        "",
        "os-nointl",
        Some(root.to_str().unwrap()),
        None,
    )
    .unwrap();
    assert_eq!(ok_both.hermesc, variant.join("hermesc"));

    // Falls back to shared bin/hermesc for existing caches without variant hermesc.
    fs::remove_file(variant.join("hermesc")).unwrap();
    let ok_fallback = hermes_sys_build::resolve_layout(
        "linux",
        "x86_64",
        "",
        "os-nointl",
        Some(root.to_str().unwrap()),
        None,
    )
    .unwrap();
    assert_eq!(ok_fallback.hermesc, root.join("bin/hermesc"));

    // Missing hermesc in both places is refused loudly.
    fs::remove_file(root.join("bin/hermesc")).unwrap();
    let err_hc = hermes_sys_build::resolve_layout(
        "linux",
        "x86_64",
        "",
        "os-nointl",
        Some(root.to_str().unwrap()),
        None,
    )
    .err()
    .expect("missing hermesc must fail");
    assert!(
        err_hc.contains("missing hermesc binary")
            && err_hc.contains("build.sh --target linux-x86_64")
    );

    // Restore variant hermesc, then test each missing archive refusal.
    fs::write(variant.join("hermesc"), "stub").unwrap();
    for archive in ["libhermesvmlean_a.a", "libjsi.a", "libboost_context.a"] {
        fs::remove_file(variant.join(archive)).unwrap();
        let err = hermes_sys_build::resolve_layout(
            "linux",
            "x86_64",
            "",
            "os-nointl",
            Some(root.to_str().unwrap()),
            None,
        )
        .err()
        .expect("missing archive must fail");
        assert!(
            err.contains(&format!("missing {archive}"))
                && err.contains(
                    "tools/hermes-thin/build.sh --target linux-x86_64 --profile os-nointl"
                ),
            "unexpected error for missing {archive}: {err}"
        );
        fs::write(variant.join(archive), "stub").unwrap();
    }

    // Android aarch64 resolves android-arm64-os-nointl (preserving main) and never suggests build.sh.
    let android_dir = root.join("android-arm64-os-nointl");
    fs::create_dir_all(&android_dir).unwrap();
    for file in [
        "libhermesvmlean_a.a",
        "libjsi.a",
        "libboost_context.a",
        "hermesc",
    ] {
        fs::write(android_dir.join(file), "stub").unwrap();
    }
    let ok_android = hermes_sys_build::resolve_layout(
        "android",
        "aarch64",
        "",
        "os-nointl",
        Some(root.to_str().unwrap()),
        None,
    )
    .expect("android-arm64-os-nointl must resolve");
    assert_eq!(ok_android.lib_dir, android_dir);
    fs::remove_file(android_dir.join("libjsi.a")).unwrap();
    let err_android = hermes_sys_build::resolve_layout(
        "android",
        "aarch64",
        "",
        "os-nointl",
        Some(root.to_str().unwrap()),
        None,
    )
    .err()
    .unwrap();
    assert!(err_android.contains("android-arm64-os-nointl") && !err_android.contains("build.sh"));

    // Linux aarch64 falls back to legacy linux-arm64-os-nointl when linux-aarch64-os-nointl is absent.
    let legacy_linux = root.join("linux-arm64-os-nointl");
    fs::create_dir_all(&legacy_linux).unwrap();
    for file in [
        "libhermesvmlean_a.a",
        "libjsi.a",
        "libboost_context.a",
        "hermesc",
    ] {
        fs::write(legacy_linux.join(file), "stub").unwrap();
    }
    let ok_legacy = hermes_sys_build::resolve_layout(
        "linux",
        "aarch64",
        "",
        "os-nointl",
        Some(root.to_str().unwrap()),
        None,
    )
    .expect("linux-arm64 fallback must resolve");
    assert_eq!(ok_legacy.lib_dir, legacy_linux);

    // When linux-aarch64-os-nointl is present, it takes precedence over linux-arm64-os-nointl.
    let primary_linux = root.join("linux-aarch64-os-nointl");
    fs::create_dir_all(&primary_linux).unwrap();
    for file in [
        "libhermesvmlean_a.a",
        "libjsi.a",
        "libboost_context.a",
        "hermesc",
    ] {
        fs::write(primary_linux.join(file), "stub").unwrap();
    }
    let ok_primary = hermes_sys_build::resolve_layout(
        "linux",
        "aarch64",
        "",
        "os-nointl",
        Some(root.to_str().unwrap()),
        None,
    )
    .expect("linux-aarch64 primary must resolve");
    assert_eq!(ok_primary.lib_dir, primary_linux);
}

#[test]
fn seeded_hourly_requires_catches_damaged_cache_and_maps_arm64() {
    let scratch = Scratch::new("hourly-requires");
    let cache = scratch.path().join("cache");
    fs::create_dir_all(&cache).unwrap();

    for rel in [
        "loop/tables/units/js-hermes-linux.toml",
        "loop/tables/units/js-hermes-sys-linux.toml",
    ] {
        let text = fs::read_to_string(repo_root().join(rel)).expect("read unit toml");
        let line = text
            .lines()
            .find(|l| l.trim_start().starts_with("requires = ["))
            .expect("requires line");
        let inner = line
            .split_once('[')
            .unwrap()
            .1
            .trim()
            .trim_end_matches(']')
            .trim();
        let req_cmd: String = unescape_toml_string(inner);

        // Absent variant directory -> skip (exit non-zero).
        let absent = Command::new("sh")
            .args(["-c", &req_cmd])
            .env("EXACT_HERMES_THIN_DIR", &cache)
            .env_remove("EXACT_HERMES_PROFILE")
            .status()
            .unwrap();
        assert!(!absent.success(), "{rel}: absent cache should skip");

        // Damaged variant directory (missing libhermesvmlean_a.a) -> DO NOT skip so build.rs refuses.
        let bin_x86 = scratch.path().join("bin-x86");
        write_exec(&bin_x86.join("uname"), "#!/bin/sh\necho x86_64\n");
        let damaged = cache.join("linux-x86_64-os-nointl");
        fs::create_dir_all(&damaged).unwrap();
        fs::write(damaged.join("libjsi.a"), "stub").unwrap();
        let orig_path = std::env::var("PATH").unwrap_or_default();
        let damaged_status = Command::new("sh")
            .args(["-c", &req_cmd])
            .env("EXACT_HERMES_THIN_DIR", &cache)
            .env_remove("EXACT_HERMES_PROFILE")
            .env("PATH", format!("{}:{orig_path}", bin_x86.display()))
            .status()
            .unwrap();
        assert!(
            damaged_status.success(),
            "{rel}: damaged variant directory must still trigger build.rs check"
        );
        fs::remove_dir_all(&damaged).unwrap();

        // Linux arm64 uname maps to linux-aarch64-os-nointl.
        let bin_arm64 = scratch.path().join("bin-arm64");
        write_exec(&bin_arm64.join("uname"), "#!/bin/sh\necho arm64\n");
        let aarch64_dir = cache.join("linux-aarch64-os-nointl");
        fs::create_dir_all(&aarch64_dir).unwrap();
        let arm64_status = Command::new("sh")
            .args(["-c", &req_cmd])
            .env("EXACT_HERMES_THIN_DIR", &cache)
            .env_remove("EXACT_HERMES_PROFILE")
            .env("PATH", format!("{}:{orig_path}", bin_arm64.display()))
            .status()
            .unwrap();
        assert!(
            arm64_status.success(),
            "{rel}: uname -m=arm64 must match linux-aarch64-os-nointl"
        );
        fs::remove_dir_all(&aarch64_dir).unwrap();

        // Legacy linux-arm64-os-nointl cache is also matched on aarch64.
        let bin_aarch64 = scratch.path().join("bin-aarch64");
        write_exec(&bin_aarch64.join("uname"), "#!/bin/sh\necho aarch64\n");
        let legacy_dir = cache.join("linux-arm64-os-nointl");
        fs::create_dir_all(&legacy_dir).unwrap();
        let legacy_status = Command::new("sh")
            .args(["-c", &req_cmd])
            .env("EXACT_HERMES_THIN_DIR", &cache)
            .env_remove("EXACT_HERMES_PROFILE")
            .env("PATH", format!("{}:{orig_path}", bin_aarch64.display()))
            .status()
            .unwrap();
        assert!(
            legacy_status.success(),
            "{rel}: aarch64 must also match legacy linux-arm64-os-nointl"
        );
        fs::remove_dir_all(&legacy_dir).unwrap();
    }
}

fn unescape_toml_string(quoted: &str) -> String {
    let inner = quoted
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .expect("double-quoted TOML string");
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next().expect("escape") {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                'n' => out.push('\n'),
                other => {
                    out.push('\\');
                    out.push(other);
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}
