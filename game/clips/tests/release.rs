//! A release build exposes no fault: every seed, its entry points and its storage are
//! development-only. Rustdoc compiles doc tests with debug assertions on in every
//! profile, so this test compiles a probe against the library this profile built:
//! in a development build the probe compiles, and in a release build each of its
//! names is refused.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The fault items, each named in a function of its own.
const PROBE: &[(&str, &str)] = &[
    (
        "Seeded",
        "pub fn a() -> exact_game_clips::Seeded { Default::default() }",
    ),
    (
        "sample_seeded",
        "pub fn b() { let _ = exact_game_clips::sample_seeded; }",
    ),
    (
        "retarget_seeded",
        "pub fn c() { let _ = exact_game_clips::retarget_seeded::<f32>; }",
    ),
    (
        "seeded",
        "pub fn d() { let _ = exact_game_clips::Library::seeded; }",
    ),
    (
        "at_seeded",
        "pub fn e() { let _ = exact_game_clips::Spring::at_seeded; }",
    ),
];

/// The library this test binary was linked with: the newest of its name beside it.
fn library(deps: &Path) -> PathBuf {
    let rlibs = std::fs::read_dir(deps)
        .expect("the test binary's directory")
        .flatten();
    let rlibs = rlibs.map(|e| e.path()).filter(|p| {
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        name.starts_with("libexact_game_clips-") && name.ends_with(".rlib")
    });
    let newest = rlibs.max_by_key(|p| p.metadata().and_then(|m| m.modified()).ok());
    newest.expect("the clips library beside the test binary")
}

/// The names of a probe a build of the library exposes: those rustc does not refuse.
fn exposed(probe: &[(&'static str, &str)]) -> Vec<&'static str> {
    let deps = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
    let name = format!("clips-probe-{}-{}", std::process::id(), probe[0].0);
    let dir = std::env::temp_dir().join(name);
    std::fs::create_dir_all(&dir).unwrap();
    let source = dir.join("probe.rs");
    let body: Vec<&str> = probe.iter().map(|(_, f)| *f).collect();
    std::fs::write(&source, body.join("\n")).unwrap();
    let extern_ = format!("exact_game_clips={}", library(&deps).display());
    let output = Command::new("rustc")
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args([
            "--edition",
            "2021",
            "--crate-type",
            "lib",
            "--emit",
            "metadata",
        ])
        .arg("-L")
        .arg(format!("dependency={}", deps.display()))
        .args(["--extern", &extern_])
        .arg("--out-dir")
        .arg(&dir)
        .arg(&source)
        .output()
        .expect("rustc runs");
    std::fs::remove_dir_all(&dir).unwrap();
    let errors = String::from_utf8_lossy(&output.stderr);
    let errors: Vec<&str> = errors.lines().filter(|l| l.starts_with("error")).collect();
    let refused = |name: &str| errors.iter().any(|l| l.contains(&format!("`{name}`")));
    probe
        .iter()
        .map(|p| p.0)
        .filter(|name| !refused(name))
        .collect()
}

#[test]
fn a_release_build_exposes_no_fault() {
    let names: Vec<&str> = PROBE.iter().map(|p| p.0).collect();
    match cfg!(debug_assertions) {
        true => assert_eq!(
            exposed(PROBE),
            names,
            "a development build exposes its faults"
        ),
        false => assert_eq!(
            exposed(PROBE),
            Vec::<&str>::new(),
            "a release build exposes them"
        ),
    }
}

/// The seed: a name every build exposes is seen as exposed.
#[test]
fn seeded_public_item_in_the_probe_is_refused() {
    let probe = [("sample", "pub fn f() { let _ = exact_game_clips::sample; }")];
    assert_eq!(exposed(&probe), ["sample"]);
}
