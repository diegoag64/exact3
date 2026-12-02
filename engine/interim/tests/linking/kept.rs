//! The link check names the declared kept path absent from a core product (LLP 1162.000 D2),
//! and refuses a product that links its rule or its door.
use super::{absent, cargo_at, demangled_symbols, scratch_parent, stripped_bytes, tools};
use std::path::Path;
use std::process::Command;

/// A declared source's kept answers: a plan with no `keep` row links none of the rule, the
/// image or the door.
pub const KEPT: &[&str] = &[
    "6runner13kept_declared",
    "20exact_engine_interim4kept",
    "11KeptAnswers",
    "12KeptDeclared",
    "16take_kept_writes",
];

#[test]
fn the_link_check_refuses_the_declared_kept_path() {
    let rule = "t _RNvMNtNtCs1_12exact_runner6runner13kept_declaredINtB4_6RunnerE9kept_hook";
    let door = "t _RNvXNtCs1_20exact_engine_interim4keptNtB2_7InteriumNtCs1_17exact_engine_api11KeptAnswers9open_kept";
    assert_eq!(absent(rule), Err(vec!["6runner13kept_declared"]));
    assert_eq!(
        absent(door),
        Err(vec!["20exact_engine_interim4kept", "11KeptAnswers"])
    );
}

/// The most stripped bytes Notes over the kept source may cost over Notes over the captured
/// source, the same plan, host and press (LLP 1162.000 D2): the image codec, the request key
/// and seeding the store before the first frame. Measured at 24,880 B on Linux x86-64. The
/// key's SHA-256 is 5,832 B of it by symbol: `sha2::sha256::compress256` 2,973 B, the SHA
/// extension's `digest_blocks` 1,914 B, the schedules and rounds 695 B, the processor feature
/// check 89 B, and the hex output 161 B, beside a 256-byte table of round constants.
pub const KEPT_ALLOWANCE: u64 = 25_000;

/// Whether a keeping product is within [`KEPT_ALLOWANCE`] of the captured one; a smaller one
/// always is.
fn within_kept_allowance(captured: u64, kept: u64) -> bool {
    kept <= captured + KEPT_ALLOWANCE
}

#[test]
fn the_kept_allowance_refuses_a_keeping_product_that_links_the_list_commit() {
    // Stripped pairs measured with the products' settings: the keeping product while its
    // constructor linked the list commit, and after.
    assert!(!within_kept_allowance(5_908_256, 6_023_104));
    assert!(within_kept_allowance(5_908_256, 5_922_144));
    assert!(within_kept_allowance(5_908_256, 5_900_000));
    assert!(!within_kept_allowance(
        5_908_256,
        5_908_256 + KEPT_ALLOWANCE + 1
    ));
}

/// Notes over the kept source against Notes over the captured source, built with the products'
/// settings: each lands the list, presses its first row and opens the note; the keeping one
/// gives an image and opens again with it. It links no staged commit and costs at most
/// [`KEPT_ALLOWANCE`] stripped bytes more. The seed, whose constructor cannot see the host's
/// links, links the list commit and is refused.
#[test]
#[ignore = "builds Notes over the captured and the kept source, optimized"]
fn notes_over_the_kept_source_costs_at_most_its_allowance_over_the_captured_source() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let target = scratch_parent(&root);
    let mut build = cargo_at(&root, &target, false);
    build.args([
        "build",
        "-p",
        "exact-engine-interim",
        "--release",
        "--config",
        "profile.release.lto=\"fat\"",
        "--config",
        "profile.release.opt-level=\"z\"",
        "--config",
        "profile.release.strip=false",
    ]);
    for package in ["exact-kernel", "exact-runner", "taffy"] {
        build.args([
            "--config",
            &format!("profile.release.package.{package}.opt-level=3"),
        ]);
    }
    let products = ["notes-captured-host", "notes-kept-host", "notes-kept-seed"];
    let binaries = tools::artifacts(build.args(products.map(|p| ["--example", p]).concat()));
    let output = tempfile::tempdir().unwrap();
    let plan = output.path().join("notes.plan");
    let notes = contract::compile_path(&root.join("apps/notes/app.contract")).unwrap();
    std::fs::write(&plan, notes.encode()).unwrap();
    let run = |name: &str, image: &[u8]| -> Vec<u8> {
        let given = output.path().join(format!("{name}.kept"));
        std::fs::write(&given, image).unwrap();
        let out = Command::new(&binaries[name])
            .arg(&plan)
            .arg(&given)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{name}: {stderr}");
        let image = out.stdout.strip_prefix(b"/notes/1\n");
        image
            .unwrap_or_else(|| panic!("{name} did not open the note: {stderr}"))
            .to_vec()
    };
    assert_eq!(run("notes-captured-host", &[]), b"");
    let image = run("notes-kept-host", &[]);
    assert!(!image.is_empty(), "the landed list gives an image");
    run("notes-kept-host", &image);
    run("notes-kept-seed", &image);
    // Seed: a host that ignores its image, as the captured one does, fails the warm launch.
    let given = output.path().join("ignored.kept");
    std::fs::write(&given, &image).unwrap();
    let ignored = Command::new(&binaries["notes-captured-host"])
        .arg(&plan)
        .arg(&given)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&ignored.stderr);
    assert!(
        !ignored.status.success() && stderr.contains("the first revision shows the saved row"),
        "a host that ignores its image passed: {stderr}"
    );
    let bytes = |name: &str| {
        stripped_bytes(
            &binaries[name],
            &output.path().join(format!("{name}.stripped")),
        )
    };
    let captured = bytes("notes-captured-host");
    let [kept, seed] = ["notes-kept-host", "notes-kept-seed"].map(bytes);
    println!(
        "Notes stripped: captured {captured} B, kept {kept} B ({:+}), seed {seed} B ({:+}), allowance {KEPT_ALLOWANCE}",
        kept as i64 - captured as i64,
        seed as i64 - captured as i64,
    );
    let staged = demangled_symbols(&binaries["notes-kept-host"]);
    assert_eq!(super::rollback::linked(&staged), Vec::<&str>::new());
    assert!(
        within_kept_allowance(captured, kept),
        "Notes over the kept source costs {} B over the captured source, over its {KEPT_ALLOWANCE}",
        kept - captured
    );
    let seeded = demangled_symbols(&binaries["notes-kept-seed"]);
    assert!(!super::rollback::linked(&seeded).is_empty());
    assert!(
        !within_kept_allowance(captured, seed),
        "the seed costs {} B and must be refused",
        seed - captured
    );
}
