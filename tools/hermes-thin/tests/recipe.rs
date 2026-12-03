//! Offline regression suite for `tools/hermes-thin/build.sh` (LLP 1198 D5, LLP 1177.010 W1).

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

static SEQ: AtomicU64 = AtomicU64::new(0);

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("canonical repo root")
}

fn host_target() -> &'static str {
    if cfg!(target_os = "macos") {
        "macos-arm64"
    } else if cfg!(target_arch = "aarch64") {
        "linux-aarch64"
    } else {
        "linux-x86_64"
    }
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = repo_root()
            .join("target")
            .join("hermes-thin-recipe-tests")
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

fn sha256_file(path: &Path) -> String {
    let out = Command::new("python3")
        .args([
            "-c",
            "import hashlib, pathlib, sys; print(hashlib.sha256(pathlib.Path(sys.argv[1]).read_bytes()).hexdigest())",
        ])
        .arg(path)
        .output()
        .expect("python3 sha256");
    assert!(out.status.success());
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

fn tree_sha256(src: &Path) -> String {
    let script = r#"
import hashlib, os, sys
from pathlib import Path
src = Path(sys.argv[1])
h = hashlib.sha256()
for p in sorted(src.rglob("*")):
    rel = str(p.relative_to(src)).encode()
    if p.is_symlink():
        h.update(b"L" + rel + b"\0" + os.readlink(p).encode() + b"\0")
    elif p.is_file():
        h.update(b"F" + rel + b"\0" + hashlib.sha256(p.read_bytes()).digest())
print(h.hexdigest())
"#;
    let out = Command::new("python3")
        .args(["-c", script])
        .arg(src)
        .output()
        .expect("python3 tree sha256");
    assert!(out.status.success());
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

fn run_script(script: &Path, args: &[&str], envs: &[(&str, &str)], remove_envs: &[&str]) -> Output {
    let mut cmd = Command::new("bash");
    cmd.arg(script).args(args);
    for key in remove_envs {
        cmd.env_remove(key);
    }
    for (k, v) in envs {
        cmd.env(k, v);
    }
    cmd.output().expect("run build.sh")
}

fn stderr_str(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn stdout_str(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Minimal replica of the repo layout (`tools/hermes-thin/{build.sh,checksums.toml}` +
/// `js/hermes-sys/patches/external-memory-cap.patch`) with a tiny verifiable source tree
/// and stub `cmake` so staging, verification, publishing, and shell portability run offline.
struct Replica {
    root: PathBuf,
    script: PathBuf,
    source: PathBuf,
    patch: PathBuf,
    bin_dir: PathBuf,
    source_sha: String,
    patch_sha: String,
}

impl Replica {
    fn new(base: &Path) -> Self {
        let root = base.join("repo");
        let tools_dir = root.join("tools/hermes-thin");
        let patch_dir = root.join("js/hermes-sys/patches");
        let source = base.join("hermes-src");
        let bin_dir = base.join("stub-bin");
        fs::create_dir_all(&tools_dir).unwrap();
        fs::create_dir_all(&patch_dir).unwrap();
        fs::create_dir_all(source.join("API/hermes")).unwrap();
        fs::create_dir_all(source.join("public/hermes/Public")).unwrap();
        fs::create_dir_all(source.join("API/jsi/jsi")).unwrap();
        fs::create_dir_all(&bin_dir).unwrap();

        let script = tools_dir.join("build.sh");
        fs::copy(repo_root().join("tools/hermes-thin/build.sh"), &script).unwrap();
        let mut perms = fs::metadata(&script).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&script, perms).unwrap();

        fs::write(source.join("API/hermes/hermes.h"), "// hermes header\n").unwrap();
        fs::write(
            source.join("public/hermes/Public/RuntimeConfig.h"),
            "// cfg\n",
        )
        .unwrap();
        fs::write(source.join("API/jsi/jsi/jsi.h"), "// jsi header\n").unwrap();
        fs::write(source.join("marker.txt"), "before\n").unwrap();

        let patch = patch_dir.join("external-memory-cap.patch");
        fs::write(
            &patch,
            "--- a/marker.txt\n+++ b/marker.txt\n@@ -1 +1 @@\n-before\n+after\n",
        )
        .unwrap();

        let source_sha = tree_sha256(&source);
        let patch_sha = sha256_file(&patch);

        Self {
            root,
            script,
            source,
            patch,
            bin_dir,
            source_sha,
            patch_sha,
        }
    }

    fn write_checksums(&self, repo_url: &str, commit: &str, targets_toml: &str) {
        let content = format!(
            "[source]\n\
             repo = \"{repo_url}\"\n\
             commit = \"{commit}\"\n\
             release_dir = \"6badada76-exact-cap1\"\n\
             source_date_epoch = 1787766250\n\
             source_tree_sha256 = \"{source_sha}\"\n\
             patch_path = \"js/hermes-sys/patches/external-memory-cap.patch\"\n\
             patch_sha256 = \"{patch_sha}\"\n\n\
             {targets_toml}\n",
            source_sha = self.source_sha,
            patch_sha = self.patch_sha,
        );
        fs::write(self.root.join("tools/hermes-thin/checksums.toml"), content).unwrap();
    }

    fn install_stub_cmake(&self, log_file: &Path, salt: &str) {
        let stub = format!(
            r#"#!/usr/bin/env bash
set -euo pipefail
LOG={log:?}
SALT={salt:?}
if [ "${{1:-}}" = "--build" ]; then
  bdir="$2"
  mkdir -p "$bdir/lib" "$bdir/jsi" "$bdir/external/boost/boost_1_86_0/libs/context" "$bdir/bin"
  printf 'BUILD:%s\n' "$*" >> "$LOG"
  printf 'vm-%s\n' "$SALT" > "$bdir/lib/libhermesvmlean_a.a"
  printf 'jsi-%s\n' "$SALT" > "$bdir/jsi/libjsi.a"
  printf 'boost-%s\n' "$SALT" > "$bdir/external/boost/boost_1_86_0/libs/context/libboost_context.a"
  printf '#!/bin/sh\necho hermesc-%s\n' "$SALT" > "$bdir/bin/hermesc"
  chmod +x "$bdir/bin/hermesc"
  printf '# stub import\n' > "$bdir/ImportHostCompilers.cmake"
  exit 0
fi
printf 'CONFIG:' >> "$LOG"
for arg in "$@"; do
  printf ' [%s]' "$arg" >> "$LOG"
done
printf '\n' >> "$LOG"
bdir=""
while [ $# -gt 0 ]; do
  if [ "$1" = "-B" ]; then bdir="$2"; shift 2; continue; fi
  shift
done
mkdir -p "$bdir"
"#,
            log = log_file.display(),
            salt = salt,
        );
        write_exec(&self.bin_dir.join("cmake"), &stub);
    }

    fn path_env(&self) -> String {
        let orig = std::env::var("PATH").unwrap_or_default();
        format!("{}:{orig}", self.bin_dir.display())
    }
}

fn sha256_bytes(bytes: &[u8]) -> String {
    let s = Scratch::new("sha");
    let f = s.path().join("data");
    fs::write(&f, bytes).unwrap();
    sha256_file(&f)
}

#[test]
fn seeded_foreign_work_dir_is_refused_and_file_survives() {
    let scratch = Scratch::new("foreign-work");
    let foreign = scratch.path().join("user-dir");
    fs::create_dir_all(foreign.join("src")).unwrap();
    let keep = foreign.join("keep.txt");
    let src_file = foreign.join("src/uncommitted.rs");
    fs::write(&keep, "do not delete\n").unwrap();
    fs::write(&src_file, "fn important() {}\n").unwrap();

    let out_dir = scratch.path().join("out");
    let script = repo_root().join("tools/hermes-thin/build.sh");
    let out = run_script(
        &script,
        &[
            "--target",
            host_target(),
            "--profile",
            "os-nointl",
            "--work",
            foreign.to_str().unwrap(),
            "--out",
            out_dir.to_str().unwrap(),
        ],
        &[],
        &["EXACT_HERMES_THIN_DIR"],
    );
    assert!(!out.status.success(), "foreign --work must be refused");
    assert!(
        stderr_str(&out).contains("refusing existing --work path"),
        "unexpected stderr: {}",
        stderr_str(&out)
    );
    assert_eq!(fs::read_to_string(&keep).unwrap(), "do not delete\n");
    assert_eq!(
        fs::read_to_string(&src_file).unwrap(),
        "fn important() {}\n"
    );
    assert!(!out_dir.exists(), "out dir must not be created on refusal");

    // Passing a real crate directory like js/hermes-sys must also be refused untouched.
    let hermes_sys = repo_root().join("js/hermes-sys");
    let out2 = run_script(
        &script,
        &[
            "--target",
            host_target(),
            "--profile",
            "os-nointl",
            "--work",
            hermes_sys.to_str().unwrap(),
            "--out",
            out_dir.to_str().unwrap(),
        ],
        &[],
        &["EXACT_HERMES_THIN_DIR"],
    );
    assert!(!out2.status.success());
    assert!(hermes_sys.join("src/lib.rs").is_file());

    // Symlink --work (including with trailing slash) must be refused untouched.
    let link = scratch.path().join("work-link");
    std::os::unix::fs::symlink(&foreign, &link).unwrap();
    let link_slash = format!("{}/", link.display());
    let out3 = run_script(
        &script,
        &[
            "--target",
            host_target(),
            "--profile",
            "os-nointl",
            "--work",
            &link_slash,
            "--out",
            out_dir.to_str().unwrap(),
        ],
        &[],
        &["EXACT_HERMES_THIN_DIR"],
    );
    assert!(!out3.status.success());
    assert!(
        stderr_str(&out3).contains("refusing symlink --work path"),
        "unexpected stderr: {}",
        stderr_str(&out3)
    );
    assert_eq!(fs::read_to_string(&keep).unwrap(), "do not delete\n");
}

#[test]
fn seeded_argument_and_removed_flag_refusals() {
    let scratch = Scratch::new("args");
    let out_dir = scratch.path().join("out");
    let script = repo_root().join("tools/hermes-thin/build.sh");

    let cases: Vec<(Vec<&str>, &str)> = vec![
        (
            vec!["--skip-artifact-check"],
            "unknown argument: --skip-artifact-check",
        ),
        (vec!["--target", "bogus"], "unsupported target 'bogus'"),
        (vec!["--profile", "bogus"], "unsupported profile 'bogus'"),
        (vec!["--jobs", "0"], "invalid --jobs '0'"),
        (vec!["--jobs", "abc"], "invalid --jobs 'abc'"),
        (vec!["--target"], "--target requires a value"),
        (vec!["--work", ""], "--work requires a non-empty value"),
        (
            if cfg!(target_os = "macos") {
                vec![
                    "--target",
                    "linux-x86_64",
                    "--out",
                    out_dir.to_str().unwrap(),
                ]
            } else {
                vec!["--target", "ios-arm64", "--out", out_dir.to_str().unwrap()]
            },
            if cfg!(target_os = "macos") {
                "requires a linux-x86_64 host"
            } else {
                "requires a macOS host with Xcode SDKs"
            },
        ),
    ];

    for (args, expected) in cases {
        let out = run_script(&script, &args, &[], &["EXACT_HERMES_THIN_DIR"]);
        assert!(
            !out.status.success(),
            "args {args:?} should fail, stdout={} stderr={}",
            stdout_str(&out),
            stderr_str(&out)
        );
        assert!(
            stderr_str(&out).contains(expected),
            "args {args:?}: expected {expected:?} in stderr, got: {}",
            stderr_str(&out)
        );
    }
    assert!(
        !out_dir.exists(),
        "out dir must not be created on argument refusal"
    );
}

#[test]
fn seeded_unrecorded_variant_cannot_write_shared_cache() {
    let scratch = Scratch::new("unrecorded-shared");
    let fake_home = scratch.path().join("home");
    fs::create_dir_all(&fake_home).unwrap();
    let script = repo_root().join("tools/hermes-thin/build.sh");

    let out = run_script(
        &script,
        &["--target", host_target(), "--profile", "o3-nointl"],
        &[("HOME", fake_home.to_str().unwrap())],
        &["EXACT_HERMES_THIN_DIR"],
    );
    assert!(
        !out.status.success(),
        "unrecorded variant must not target shared cache"
    );
    assert!(
        stderr_str(&out).contains("no recorded digests") && stderr_str(&out).contains("--out"),
        "unexpected stderr: {}",
        stderr_str(&out)
    );
    assert!(!fake_home.join(".cache").exists());

    // Passing the shared default cache path explicitly via --out is also refused.
    let shared = fake_home.join(".cache/exact/hermes-thin/6badada76-exact-cap1");
    let out2 = run_script(
        &script,
        &[
            "--target",
            host_target(),
            "--profile",
            "o3-nointl",
            "--out",
            shared.to_str().unwrap(),
        ],
        &[("HOME", fake_home.to_str().unwrap())],
        &["EXACT_HERMES_THIN_DIR"],
    );
    assert!(!out2.status.success());
    assert!(stderr_str(&out2).contains("no recorded digests"));
    assert!(!shared.exists());
}

#[test]
fn seeded_tampered_source_tree_is_refused() {
    let scratch = Scratch::new("tampered-src");
    let bad_src = scratch.path().join("bad-src");
    let out_dir = scratch.path().join("out");
    fs::create_dir_all(&bad_src).unwrap();
    fs::write(bad_src.join("file.txt"), "tampered\n").unwrap();

    let script = repo_root().join("tools/hermes-thin/build.sh");
    let out = run_script(
        &script,
        &[
            "--target",
            host_target(),
            "--profile",
            "os-nointl",
            "--source",
            bad_src.to_str().unwrap(),
            "--out",
            out_dir.to_str().unwrap(),
        ],
        &[],
        &["EXACT_HERMES_THIN_DIR"],
    );
    assert!(
        !out.status.success(),
        "tampered source tree must be refused"
    );
    assert!(
        stderr_str(&out).contains("source tree digest mismatch"),
        "unexpected stderr: {}",
        stderr_str(&out)
    );
    assert!(
        !out_dir.exists(),
        "out dir must not be created on source refusal"
    );
}

#[test]
fn seeded_tampered_patch_is_refused() {
    let scratch = Scratch::new("tampered-patch");
    let replica = Replica::new(scratch.path());
    replica.write_checksums(
        "file:///unused",
        "0000000000000000000000000000000000000000",
        "",
    );
    fs::write(&replica.patch, "tampered patch bytes\n").unwrap();

    let out_dir = scratch.path().join("out");
    let out = run_script(
        &replica.script,
        &[
            "--target",
            host_target(),
            "--profile",
            "os-nointl",
            "--source",
            replica.source.to_str().unwrap(),
            "--out",
            out_dir.to_str().unwrap(),
        ],
        &[],
        &["EXACT_HERMES_THIN_DIR"],
    );
    assert!(!out.status.success(), "tampered patch must be refused");
    assert!(
        stderr_str(&out).contains("patch digest mismatch"),
        "unexpected stderr: {}",
        stderr_str(&out)
    );
    assert!(!out_dir.exists());
}

#[test]
fn seeded_incomplete_recorded_stanza_is_refused() {
    let scratch = Scratch::new("incomplete-stanza");
    let replica = Replica::new(scratch.path());
    let variant = format!("{}-os-nointl", host_target());
    // Omit libjsi.a from the recorded variant stanza.
    let stanza = format!(
        "[targets.\"{variant}\"]\n\
         \"libhermesvmlean_a.a\" = \"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\"\n\
         \"libboost_context.a\" = \"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\"\n\
         \"hermesc\" = \"cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc\"\n"
    );
    replica.write_checksums(
        "file:///unused",
        "0000000000000000000000000000000000000000",
        &stanza,
    );

    let out_dir = scratch.path().join("out");
    let out = run_script(
        &replica.script,
        &[
            "--target",
            host_target(),
            "--profile",
            "os-nointl",
            "--source",
            replica.source.to_str().unwrap(),
            "--out",
            out_dir.to_str().unwrap(),
        ],
        &[],
        &["EXACT_HERMES_THIN_DIR"],
    );
    assert!(
        !out.status.success(),
        "incomplete recorded stanza must be refused"
    );
    let err = stderr_str(&out);
    assert!(
        err.contains("missing recorded digest") && err.contains("libjsi.a"),
        "unexpected stderr: {err}"
    );
    assert!(!out_dir.exists());
}

#[test]
fn seeded_failed_digest_verification_leaves_live_cache_unchanged() {
    let scratch = Scratch::new("atomic-refusal");
    let replica = Replica::new(scratch.path());
    let variant = format!("{}-os-nointl", host_target());
    let log = scratch.path().join("cmake.log");
    replica.install_stub_cmake(&log, "new-bad");

    let stanza = format!(
        "[targets.\"{variant}\"]\n\
         \"libhermesvmlean_a.a\" = \"{}\"\n\
         \"libjsi.a\" = \"0000000000000000000000000000000000000000000000000000000000000000\"\n\
         \"libboost_context.a\" = \"{}\"\n\
         \"hermesc\" = \"{}\"\n",
        sha256_bytes(b"vm-new-bad\n"),
        sha256_bytes(b"boost-new-bad\n"),
        sha256_bytes(b"#!/bin/sh\necho hermesc-new-bad\n"),
    );
    replica.write_checksums(
        "file:///unused",
        "0000000000000000000000000000000000000000",
        &stanza,
    );

    // Pre-populate a live cache that must remain byte-for-byte untouched after refusal.
    let live = scratch.path().join("live-cache");
    let live_var = live.join(&variant);
    fs::create_dir_all(live.join("include/hermes")).unwrap();
    fs::create_dir_all(&live_var).unwrap();
    fs::write(live.join("include/hermes/hermes.h"), "LIVE-HEADER\n").unwrap();
    fs::write(live_var.join("libhermesvmlean_a.a"), "LIVE-VM\n").unwrap();
    fs::write(live_var.join("libjsi.a"), "LIVE-JSI\n").unwrap();
    fs::write(live_var.join("libboost_context.a"), "LIVE-BOOST\n").unwrap();
    fs::write(live_var.join("hermesc"), "LIVE-HERMESC\n").unwrap();
    fs::write(live_var.join("SHA256SUMS"), "LIVE-SUMS\n").unwrap();

    let path_env = replica.path_env();
    let out = run_script(
        &replica.script,
        &[
            "--target",
            host_target(),
            "--profile",
            "os-nointl",
            "--source",
            replica.source.to_str().unwrap(),
            "--out",
            live.to_str().unwrap(),
        ],
        &[("PATH", &path_env)],
        &["EXACT_HERMES_THIN_DIR"],
    );
    assert!(!out.status.success(), "digest mismatch must fail");
    let err = stderr_str(&out);
    assert!(
        err.contains("digest mismatch") && err.contains("libjsi.a"),
        "unexpected stderr: {err}"
    );
    assert_eq!(
        fs::read_to_string(live.join("include/hermes/hermes.h")).unwrap(),
        "LIVE-HEADER\n"
    );
    assert_eq!(
        fs::read_to_string(live_var.join("libhermesvmlean_a.a")).unwrap(),
        "LIVE-VM\n"
    );
    assert_eq!(
        fs::read_to_string(live_var.join("libjsi.a")).unwrap(),
        "LIVE-JSI\n"
    );
    assert_eq!(
        fs::read_to_string(live_var.join("libboost_context.a")).unwrap(),
        "LIVE-BOOST\n"
    );
    assert_eq!(
        fs::read_to_string(live_var.join("hermesc")).unwrap(),
        "LIVE-HERMESC\n"
    );
    assert_eq!(
        fs::read_to_string(live_var.join("SHA256SUMS")).unwrap(),
        "LIVE-SUMS\n"
    );
    let stage_leftovers: Vec<_> = fs::read_dir(&live)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().starts_with(".stage-"))
        .collect();
    assert!(
        stage_leftovers.is_empty(),
        "leftover staging dirs: {stage_leftovers:?}"
    );
}

#[test]
fn staged_publish_verifies_relative_manifest_and_isolates_profiles() {
    let scratch = Scratch::new("publish-isolate");
    let replica = Replica::new(scratch.path());

    // Build a real local git repository so the direct-URL fetch path runs offline without origin.
    let upstream = scratch.path().join("upstream.git");
    fs::create_dir_all(&upstream).unwrap();
    let git_init = Command::new("git")
        .args(["init", "-q"])
        .current_dir(&upstream)
        .status()
        .unwrap();
    assert!(git_init.success());
    for entry in [
        "API/hermes/hermes.h",
        "public/hermes/Public/RuntimeConfig.h",
        "API/jsi/jsi/jsi.h",
        "marker.txt",
    ] {
        let dst = upstream.join(entry);
        fs::create_dir_all(dst.parent().unwrap()).unwrap();
        fs::copy(replica.source.join(entry), &dst).unwrap();
    }
    assert!(Command::new("git")
        .args(["config", "user.email", "test@example.invalid"])
        .current_dir(&upstream)
        .status()
        .unwrap()
        .success());
    assert!(Command::new("git")
        .args(["config", "user.name", "Test"])
        .current_dir(&upstream)
        .status()
        .unwrap()
        .success());
    assert!(Command::new("git")
        .args(["config", "uploadpack.allowAnySHA1InWant", "true"])
        .current_dir(&upstream)
        .status()
        .unwrap()
        .success());
    assert!(Command::new("git")
        .args(["add", "."])
        .current_dir(&upstream)
        .status()
        .unwrap()
        .success());
    assert!(Command::new("git")
        .args(["commit", "-q", "-m", "fixture"])
        .current_dir(&upstream)
        .status()
        .unwrap()
        .success());
    let commit = String::from_utf8(
        Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(&upstream)
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .to_string();

    let variant_os = format!("{}-os-nointl", host_target());
    let variant_o3 = format!("{}-o3-nointl", host_target());
    let log = scratch.path().join("cmake.log");
    replica.install_stub_cmake(&log, "os");

    let stanza = format!(
        "[targets.\"{variant_os}\"]\n\
         \"libhermesvmlean_a.a\" = \"{}\"\n\
         \"libjsi.a\" = \"{}\"\n\
         \"libboost_context.a\" = \"{}\"\n\
         \"hermesc\" = \"{}\"\n",
        sha256_bytes(b"vm-os\n"),
        sha256_bytes(b"jsi-os\n"),
        sha256_bytes(b"boost-os\n"),
        sha256_bytes(b"#!/bin/sh\necho hermesc-os\n"),
    );
    let url = format!("file://{}", upstream.display());
    replica.write_checksums(&url, &commit, &stanza);

    let out_dir = scratch.path().join("cache");
    let path_env = replica.path_env();
    // Run WITHOUT --source to exercise direct URL git fetch.
    let out1 = run_script(
        &replica.script,
        &[
            "--target",
            host_target(),
            "--profile",
            "os-nointl",
            "--out",
            out_dir.to_str().unwrap(),
        ],
        &[("PATH", &path_env)],
        &["EXACT_HERMES_THIN_DIR"],
    );
    assert!(
        out1.status.success(),
        "os-nointl publish failed: stdout={} stderr={}",
        stdout_str(&out1),
        stderr_str(&out1)
    );
    assert!(
        !out_dir.join("bin").exists(),
        "shared bin/ must not be written"
    );
    let os_dir = out_dir.join(&variant_os);
    let os_hermesc_before = fs::read(os_dir.join("hermesc")).unwrap();
    let os_sums_before = fs::read_to_string(os_dir.join("SHA256SUMS")).unwrap();
    assert!(
        !os_sums_before.contains("bin/hermesc"),
        "manifest must be relative to variant dir"
    );

    // Verify `sha256sum -c SHA256SUMS` (or `shasum -a 256 -c`) succeeds inside the variant directory.
    let check_cmd = if Command::new("sha256sum").arg("--version").output().is_ok() {
        Command::new("sha256sum")
            .args(["-c", "SHA256SUMS"])
            .current_dir(&os_dir)
            .output()
    } else {
        Command::new("shasum")
            .args(["-a", "256", "-c", "SHA256SUMS"])
            .current_dir(&os_dir)
            .output()
    }
    .expect("run sha256sum -c");
    assert!(
        check_cmd.status.success(),
        "SHA256SUMS verification failed: stdout={} stderr={}",
        stdout_str(&check_cmd),
        stderr_str(&check_cmd)
    );

    // Build o3-nointl with distinct compiler bytes into the same cache; os-nointl must stay intact.
    replica.install_stub_cmake(&log, "o3");
    let out2 = run_script(
        &replica.script,
        &[
            "--target",
            host_target(),
            "--profile",
            "o3-nointl",
            "--source",
            replica.source.to_str().unwrap(),
            "--out",
            out_dir.to_str().unwrap(),
        ],
        &[("PATH", &path_env)],
        &["EXACT_HERMES_THIN_DIR"],
    );
    assert!(
        out2.status.success(),
        "o3-nointl publish failed: stdout={} stderr={}",
        stdout_str(&out2),
        stderr_str(&out2)
    );
    let o3_dir = out_dir.join(&variant_o3);
    assert_eq!(fs::read(os_dir.join("hermesc")).unwrap(), os_hermesc_before);
    assert_eq!(
        fs::read_to_string(os_dir.join("SHA256SUMS")).unwrap(),
        os_sums_before
    );
    assert_ne!(fs::read(o3_dir.join("hermesc")).unwrap(), os_hermesc_before);

    // Verify build.sh never adds or fetches an origin remote.
    let build_sh = fs::read_to_string(repo_root().join("tools/hermes-thin/build.sh")).unwrap();
    assert!(
        !build_sh.contains("remote add"),
        "build.sh must not add a named git remote"
    );
    assert!(
        !build_sh.contains("fetch --depth 1 origin"),
        "build.sh must fetch directly from URL"
    );
}

#[test]
fn shell_check_old_bash_set_u_and_paths_with_spaces() {
    let script_path = repo_root().join("tools/hermes-thin/build.sh");
    let syntax = Command::new("bash")
        .args(["-n"])
        .arg(&script_path)
        .output()
        .unwrap();
    assert!(
        syntax.status.success(),
        "bash -n failed: {}",
        stderr_str(&syntax)
    );

    // Guard against Bash 3.2 `set -u` unbound-variable aborts on empty arrays.
    let source_text = fs::read_to_string(&script_path).unwrap();
    assert!(
        !source_text.contains("=()"),
        "build.sh must not declare empty arrays that abort under Bash 3.2 set -u"
    );

    // Simulate a Darwin arm64 host (without needing a Mac) across macos-arm64, ios-arm64, ios-sim-arm64.
    let scratch = Scratch::new("shell-portability");
    let replica = Replica::new(scratch.path());
    replica.write_checksums(
        "file:///unused",
        "0000000000000000000000000000000000000000",
        "",
    );
    let log = scratch.path().join("darwin-cmake.log");
    replica.install_stub_cmake(&log, "mac");
    write_exec(
        &replica.bin_dir.join("uname"),
        "#!/usr/bin/env bash\ncase \"${1:-}\" in\n  -s) echo Darwin ;;\n  -m) echo arm64 ;;\n  *) echo Darwin ;;\nesac\n",
    );
    let path_env = replica.path_env();
    for (target, expect_platform, expect_host_import) in [
        ("macos-arm64", "HERMES_APPLE_TARGET_PLATFORM=macosx", false),
        ("ios-arm64", "HERMES_APPLE_TARGET_PLATFORM=iphoneos", true),
        (
            "ios-sim-arm64",
            "HERMES_APPLE_TARGET_PLATFORM=iphonesimulator",
            true,
        ),
    ] {
        let _ = fs::remove_file(&log);
        let out_dir = scratch.path().join(format!("out-{target}"));
        let out = run_script(
            &replica.script,
            &[
                "--target",
                target,
                "--profile",
                "os-nointl",
                "--source",
                replica.source.to_str().unwrap(),
                "--out",
                out_dir.to_str().unwrap(),
            ],
            &[("PATH", &path_env)],
            &["EXACT_HERMES_THIN_DIR"],
        );
        assert!(
            out.status.success(),
            "simulated Darwin {target} failed: stdout={} stderr={}",
            stdout_str(&out),
            stderr_str(&out)
        );
        let logged = fs::read_to_string(&log).unwrap();
        assert!(
            logged.contains(expect_platform),
            "{target}: missing {expect_platform} in {logged}"
        );
        assert!(
            !logged.contains("ARCHIVE_CREATE"),
            "{target}: Linux archive flags must not be passed on Darwin"
        );
        assert_eq!(
            logged.contains("IMPORT_HOST_COMPILERS="),
            expect_host_import
        );
        assert!(out_dir
            .join(format!("{target}-os-nointl/hermesc"))
            .is_file());
    }

    // Paths with spaces: pass build.sh's exact -DCMAKE_C_FLAGS argument through real CMake + Ninja.
    let spaced_root = scratch.path().join("Exact Work");
    fs::create_dir_all(&spaced_root).unwrap();
    let spaced_replica = Replica::new(&spaced_root);
    fs::write(
        spaced_replica.source.join("CMakeLists.txt"),
        "cmake_minimum_required(VERSION 3.20)\nproject(p C)\nadd_library(p STATIC a.c)\n",
    )
    .unwrap();
    fs::write(
        spaced_replica.source.join("a.c"),
        "const char* f(void) { return __FILE__; }\n",
    )
    .unwrap();
    let spaced_source_sha = tree_sha256(&spaced_replica.source);
    let spaced_checksums = format!(
        "[source]\n\
         repo = \"file:///unused\"\n\
         commit = \"0000000000000000000000000000000000000000\"\n\
         release_dir = \"6badada76-exact-cap1\"\n\
         source_date_epoch = 1787766250\n\
         source_tree_sha256 = \"{spaced_source_sha}\"\n\
         patch_path = \"js/hermes-sys/patches/external-memory-cap.patch\"\n\
         patch_sha256 = \"{}\"\n",
        spaced_replica.patch_sha
    );
    fs::write(
        spaced_replica.root.join("tools/hermes-thin/checksums.toml"),
        spaced_checksums,
    )
    .unwrap();
    let spaced_log = spaced_root.join("cmake space.log");
    let real_cmake = Command::new("which")
        .arg("cmake")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8(o.stdout).unwrap().trim().to_string())
        .unwrap_or_default();
    let has_real_ninja = Command::new("ninja").arg("--version").output().is_ok();
    let probe_archive = spaced_root.join("built-libp.a");
    let spaced_cmake_stub = format!(
        r#"#!/usr/bin/env bash
set -euo pipefail
LOG={log:?}
REAL_CMAKE={real_cmake:?}
HAS_NINJA={has_ninja}
PROBE_OUT={probe_out:?}
if [ "${{1:-}}" = "--build" ]; then
  bdir="$2"
  if [ "$HAS_NINJA" = "1" ] && [ -n "$REAL_CMAKE" ]; then
    "$REAL_CMAKE" --build "$bdir"
    cp "$bdir/libp.a" "$PROBE_OUT"
  fi
  mkdir -p "$bdir/lib" "$bdir/jsi" "$bdir/external/boost/boost_1_86_0/libs/context" "$bdir/bin"
  printf 'vm-space\n' > "$bdir/lib/libhermesvmlean_a.a"
  printf 'jsi-space\n' > "$bdir/jsi/libjsi.a"
  printf 'boost-space\n' > "$bdir/external/boost/boost_1_86_0/libs/context/libboost_context.a"
  printf '#!/bin/sh\necho hermesc-space\n' > "$bdir/bin/hermesc"
  chmod +x "$bdir/bin/hermesc"
  exit 0
fi
sdir="" bdir="" cflags=""
for arg in "$@"; do
  printf ' [%s]' "$arg" >> "$LOG"
done
printf '\n' >> "$LOG"
while [ $# -gt 0 ]; do
  case "$1" in
    -S) sdir="$2"; shift 2 ;;
    -B) bdir="$2"; shift 2 ;;
    -DCMAKE_C_FLAGS=*) cflags="${{1#-DCMAKE_C_FLAGS=}}"; shift ;;
    *) shift ;;
  esac
done
if [ "$HAS_NINJA" = "1" ] && [ -n "$REAL_CMAKE" ]; then
  "$REAL_CMAKE" -S "$sdir" -B "$bdir" -G Ninja "-DCMAKE_C_FLAGS=$cflags"
else
  mkdir -p "$bdir"
fi
"#,
        log = spaced_log.display(),
        real_cmake = real_cmake,
        has_ninja = if has_real_ninja { "1" } else { "0" },
        probe_out = probe_archive.display(),
    );
    write_exec(&spaced_replica.bin_dir.join("cmake"), &spaced_cmake_stub);

    let spaced_work = spaced_root.join("work dir");
    let spaced_out = spaced_root.join("out dir");
    let spaced_path_env = spaced_replica.path_env();

    let out = run_script(
        &spaced_replica.script,
        &[
            "--target",
            host_target(),
            "--profile",
            "os-nointl",
            "--source",
            spaced_replica.source.to_str().unwrap(),
            "--work",
            spaced_work.to_str().unwrap(),
            "--out",
            spaced_out.to_str().unwrap(),
        ],
        &[("PATH", &spaced_path_env)],
        &["EXACT_HERMES_THIN_DIR"],
    );
    assert!(
        out.status.success(),
        "spaced path build failed: stdout={} stderr={}",
        stdout_str(&out),
        stderr_str(&out)
    );
    // Caller-named --work directory survives exit, while its per-invocation run.* subdir is cleaned.
    assert!(
        spaced_work.is_dir(),
        "caller-named --work directory must not be deleted"
    );
    let remaining_runs: Vec<_> = fs::read_dir(&spaced_work)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().starts_with("run."))
        .collect();
    assert!(
        remaining_runs.is_empty(),
        "invocation scratch dir leaked: {remaining_runs:?}"
    );

    let logged = fs::read_to_string(&spaced_log).unwrap();
    let cflags = logged
        .split(" [")
        .find_map(|tok| tok.strip_prefix("-DCMAKE_C_FLAGS="))
        .and_then(|rest| rest.split(']').next())
        .expect("captured -DCMAKE_C_FLAGS");
    assert!(
        cflags.contains("\"-ffile-prefix-map=") && cflags.contains("Exact Work"),
        "expected quoted prefix-map flag with spaced path, got: {cflags}"
    );
    if has_real_ninja && !real_cmake.is_empty() {
        let bytes = fs::read(&probe_archive).expect("real cmake/ninja output archive");
        assert!(
            bytes
                .windows(b"/hermes-src/a.c".len())
                .any(|w| w == b"/hermes-src/a.c"),
            "prefix-map did not remap spaced source path in real cmake+ninja build"
        );
        assert!(
            !bytes
                .windows(b"Exact Work".len())
                .any(|w| w == b"Exact Work"),
            "raw spaced path leaked into archive"
        );
    }
}
