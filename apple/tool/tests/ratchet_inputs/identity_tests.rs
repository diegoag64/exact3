use super::{check_stored, compare, digest, word, Artifact, Image};
use std::{fs, path::Path, process::Command};

const RUST: &str = r#"
#[repr(C)]
pub struct Constant(&'static str, u32, u32);

// This live data has the same layout as a Location, but is a named constant.
#[no_mangle]
pub static PROBE_CONSTANT: Constant = Constant("probe.rs", 101, 3);

#[no_mangle]
pub extern "C" fn rust_probe() -> u32 {
    let n = unsafe { std::ptr::read_volatile(&PROBE_CONSTANT.1) };
    [11, 13][n as usize]
}
"#;
const MAIN: &str = "extern unsigned rust_probe(void); int main(void) { return rust_probe(); }";
const EXTRA: &str = "__attribute__((used,noinline)) int added_function(void) { return 7; }";

fn run(dir: &Path, tool: &str, args: &[&str]) {
    let output = Command::new(tool)
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{tool} {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn link_device(dir: &Path, name: &str, c: &str, archive: Option<&str>) {
    fs::write(dir.join("main.c"), c).unwrap();
    let flags = format!("-Wl,-no_adhoc_codesign,-dead_strip,-map,{name}.map");
    let mut args = vec![
        "--sdk",
        "iphoneos",
        "clang",
        "-target",
        "arm64-apple-ios16.0",
        "-Oz",
        &flags,
        "main.c",
    ];
    args.extend(archive);
    args.extend(["-o", name]);
    run(dir, "xcrun", &args);
    run(dir, "xcrun", &["strip", name]);
}

fn link_rust(dir: &Path, name: &str, rust: &str, c: &str) {
    fs::write(dir.join("probe.rs"), rust).unwrap();
    run(
        dir,
        "rustc",
        &[
            "--crate-type",
            "staticlib",
            "--target",
            "aarch64-apple-ios",
            "-O",
            "-C",
            "panic=abort",
            "probe.rs",
            "-o",
            "libprobe.a",
        ],
    );
    link_device(dir, name, c, Some("libprobe.a"));
}

fn flip_uuid(bytes: &mut [u8]) {
    let mut at = 32;
    while word(bytes, at).unwrap() != 0x1b {
        at += word(bytes, at + 4).unwrap() as usize;
    }
    bytes[at + 8] ^= 1;
}

#[test]
#[ignore = "links device executables with the platform linker"]
fn device_byte_comparison_excludes_uuid_and_checks_code_and_constants() {
    let dir = exact_apple_tool::root().join("target/lane/product-identity-smoke");
    fs::create_dir_all(&dir).unwrap();
    link_device(
        &dir,
        "base",
        "__attribute__((used)) const unsigned fixture = 7; int main(void) { return 0; }",
        None,
    );
    let executable = dir.join("base");
    let candidate = dir.join("seed");
    let link_map = dir.join("base.map");
    let compare_to_base = || {
        compare(
            Artifact {
                executable: &executable,
                link_map: &link_map,
            },
            Artifact {
                executable: &candidate,
                link_map: &link_map,
            },
        )
    };
    let raw = fs::read(executable.as_path()).unwrap();
    let mut seed = raw.clone();
    flip_uuid(&mut seed);
    fs::write(&candidate, seed).unwrap();
    assert_eq!(compare_to_base().unwrap(), "content-identical");

    let image = Image::read(raw.clone()).unwrap();
    for section in ["__TEXT,__text", "__TEXT,__const"] {
        let at = image.sections[section].offset.unwrap();
        let mut seed = raw.clone();
        seed[at] ^= 1;
        fs::write(&candidate, seed).unwrap();
        let refusal = compare_to_base().unwrap_err();
        assert!(
            refusal.contains("outside source locations") && refusal.contains(section),
            "{refusal}"
        );
    }
}

#[test]
#[ignore = "links the Rust device release controls and their mutations"]
fn device_release_distinguishes_locations_from_linked_code_and_data() {
    let dir = exact_apple_tool::root().join("target/lane/product-identity-seeds");
    fs::create_dir_all(&dir).unwrap();
    let panic_site = "    [11, 13]";
    let constant = "101, 3";
    assert_eq!(RUST.matches(panic_site).count(), 1);
    assert_eq!(RUST.matches(constant).count(), 1);
    let (before, panic) = RUST.split_once(panic_site).unwrap();
    let (constant_before, constant_after) = RUST.split_once(constant).unwrap();
    link_rust(&dir, "base", RUST, MAIN);
    link_rust(&dir, "unchanged", RUST, MAIN);
    link_rust(
        &dir,
        "moved",
        &format!("{before}\n    [11, 13]{panic}"),
        MAIN,
    );
    link_rust(&dir, "function", RUST, &format!("{MAIN}\n{EXTRA}"));
    link_rust(
        &dir,
        "constant",
        &format!("{constant_before}102, 3{constant_after}"),
        MAIN,
    );

    let baseline = fs::read(dir.join("base")).unwrap();
    let mut uuid = baseline.clone();
    flip_uuid(&mut uuid);
    fs::write(dir.join("uuid"), uuid).unwrap();
    fs::copy(dir.join("base.map"), dir.join("uuid.map")).unwrap();

    for seed in ["moved", "constant"] {
        let product = fs::read(dir.join(seed)).unwrap();
        assert_eq!(
            baseline.len(),
            product.len(),
            "{seed} must preserve file size"
        );
        assert_ne!(
            digest(&baseline).unwrap(),
            digest(&product).unwrap(),
            "{seed} must change content"
        );
    }
    let mut failures = Vec::new();
    for (name, accepted, message) in [
        ("unchanged", true, "content-identical"),
        ("uuid", true, "content-identical"),
        ("moved", true, "1 bytes of source locations differ"),
        ("function", false, "added symbol _added_function"),
        (
            "constant",
            false,
            "outside source locations: {\"__DATA_CONST,__const\": 1}",
        ),
    ] {
        let result = compare(
            Artifact {
                executable: &dir.join("base"),
                link_map: &dir.join("base.map"),
            },
            Artifact {
                executable: &dir.join(name),
                link_map: &dir.join(format!("{name}.map")),
            },
        );
        eprintln!("{name}: {result:?}");
        if result.is_ok() != accepted || !result.unwrap_or_else(|error| error).contains(message) {
            failures.push(format!(
                "{name} must {} with {message:?}",
                if accepted { "pass" } else { "fail" }
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));

    let image = Image::read(baseline.clone()).unwrap();
    let sections: std::collections::BTreeMap<_, _> = image
        .sections
        .iter()
        .map(|(name, section)| (name.as_str(), section.size))
        .collect();
    let mut stored = serde_json::json!({
        "executable_bytes": baseline.len(),
        "content_sha256": digest(&baseline).unwrap(),
        "sections": sections,
    });
    let moved = fs::read(dir.join("moved")).unwrap();
    check_stored("location seed", &moved, &stored).unwrap();
    stored["sections"]["__TEXT,__text"] = (sections["__TEXT,__text"] - 1).into();
    let error = check_stored("section seed", &moved, &stored).unwrap_err();
    assert!(
        error.contains("__TEXT,__text") && error.contains("+1 byte"),
        "{error}"
    );
}
