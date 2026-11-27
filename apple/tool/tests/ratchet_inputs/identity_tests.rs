use super::{
    check_stored, collection_window_symbols, compare, digest, require_collection_window_selection,
    require_no_turn_record_readers, symbol_differences, symbols, word, Artifact, Image, Symbol,
};
use std::{fmt::Write, fs, path::Path, process::Command, time::Instant};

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

const MAP_HEADER: &str = "# Symbols:\n# Address\tSize\tFile  Name\n";
const MAIN_ROW: &str = "0x1000\t0x4\t[  1] _main\n";
const ANON_ROWS: &str = "0x1004\t0x2\t[  1] l003\n0x1006\t0x2\t[  1] l007\n";
const RENUMBERED_ROWS: &str = "0x1004\t0x2\t[  1] l019\n0x1006\t0x2\t[  1] l1008\n";

#[test]
fn only_live_turn_record_readers_refuse_a_device_release() {
    let main = format!("{MAP_HEADER}{MAIN_ROW}");
    let readers = [
        "_exact_session_drive",
        "_exact_clock_shown_drive",
        "_exact_app_calls_exchange",
    ];
    for reader in readers {
        let live = format!("{main}0x1004\t0x2\t[  1] {reader}\n");
        let failure = require_no_turn_record_readers("Notes", live.as_bytes()).unwrap_err();
        assert!(failure.contains(&format!(
            "device release links turn-record readers {reader}"
        )));
        let dead = format!("{main}# Dead Stripped Symbols:\n<<dead>>\t0x2\t[  1] {reader}\n");
        require_no_turn_record_readers("Notes", dead.as_bytes()).unwrap();
    }
    assert!(require_no_turn_record_readers("Notes", b"").is_err());
}

#[test]
fn live_collection_windows_follow_the_device_registry_selection() {
    let main = format!("{MAP_HEADER}{MAIN_ROW}");
    let window = "__ZN10Collection23realize_window_with_row17h1234567890abcdefE";
    let live = format!("{main}0x1004\t0x2\t[  1] {window}\n0x1006\t0x2\t[  1] {window}.1\n");
    let windows = collection_window_symbols(live.as_bytes()).unwrap();
    require_collection_window_selection("List", true, &windows).unwrap();
    let failure = require_collection_window_selection("Hello", false, &windows).unwrap_err();
    assert_eq!(
        failure,
        format!("Hello: device release links 2 live collection window symbols (first {window}); a product that selects no lists entry must not link the collection window; find what takes its address at construction")
    );
    let dead = format!("{main}# Dead Stripped Symbols:\n<<dead>>\t0x2\t[  1] {window}\n");
    let windows = collection_window_symbols(dead.as_bytes()).unwrap();
    require_collection_window_selection("Hello", false, &windows).unwrap();
    let failure = require_collection_window_selection("List", true, &windows).unwrap_err();
    assert_eq!(
        failure,
        "List: a product that selects the lists entry has no live collection window symbols; update the matcher"
    );
    assert!(collection_window_symbols(b"").is_err());
}

fn synthetic_executable() -> Vec<u8> {
    const HEADER: usize = 32;
    const UUID: usize = 24;
    const SEGMENT: usize = 72;
    const SECTION: usize = 80;
    const TEXT: usize = HEADER + UUID + SEGMENT + SECTION;
    let mut bytes = vec![0; TEXT + 8];
    bytes[..4].copy_from_slice(&0xfeedfacfu32.to_le_bytes());
    bytes[16..20].copy_from_slice(&2u32.to_le_bytes());
    bytes[20..24].copy_from_slice(&((TEXT - HEADER) as u32).to_le_bytes());
    bytes[HEADER..HEADER + 4].copy_from_slice(&0x1bu32.to_le_bytes());
    bytes[HEADER + 4..HEADER + 8].copy_from_slice(&(UUID as u32).to_le_bytes());
    let segment = &mut bytes[HEADER + UUID..TEXT];
    segment[..4].copy_from_slice(&0x19u32.to_le_bytes());
    segment[4..8].copy_from_slice(&((SEGMENT + SECTION) as u32).to_le_bytes());
    segment[64..68].copy_from_slice(&1u32.to_le_bytes());
    let section = &mut segment[SEGMENT..];
    section[..6].copy_from_slice(b"__text");
    section[16..22].copy_from_slice(b"__TEXT");
    section[32..40].copy_from_slice(&0x1000u64.to_le_bytes());
    section[40..48].copy_from_slice(&8u64.to_le_bytes());
    section[48..52].copy_from_slice(&(TEXT as u32).to_le_bytes());
    bytes
}

fn compare_synthetic(
    case: &str,
    before_map: &str,
    after_map: &str,
    change_bytes: bool,
) -> Result<String, String> {
    let dir = exact_apple_tool::root().join("target/lane").join(case);
    fs::create_dir_all(&dir).unwrap();
    let (before, after) = (dir.join("before"), dir.join("after"));
    let (before_link_map, after_link_map) = (dir.join("before.map"), dir.join("after.map"));
    let mut bytes = synthetic_executable();
    fs::write(&before, &bytes).unwrap();
    if change_bytes {
        *bytes.last_mut().unwrap() ^= 1;
    }
    fs::write(&after, bytes).unwrap();
    fs::write(&before_link_map, before_map).unwrap();
    fs::write(&after_link_map, after_map).unwrap();
    compare(
        Artifact {
            executable: &before,
            link_map: &before_link_map,
        },
        Artifact {
            executable: &after,
            link_map: &after_link_map,
        },
    )
}

#[test]
fn identical_executables_accept_renumbered_anonymous_labels() {
    let before = format!("{MAP_HEADER}{MAIN_ROW}{ANON_ROWS}");
    let after = format!("{MAP_HEADER}{MAIN_ROW}{RENUMBERED_ROWS}");
    assert_eq!(
        compare_synthetic("renumbered-labels", &before, &after, false).unwrap(),
        "content-identical"
    );
}

#[test]
fn a_digest_difference_is_not_judged_without_a_control() {
    let mut bytes = synthetic_executable();
    let stored = serde_json::json!({
        "content_sha256": digest(&bytes).unwrap(),
    });
    let product = exact_apple_tool::build::Product {
        bundle: "synthetic/Hello.app".into(),
        executable: "synthetic/Hello.app/Hello".into(),
        identifier: "org.exact.synthetic".into(),
        executable_bytes: bytes.len() as u64,
        bundle_bytes: bytes.len() as u64,
        ledger: Default::default(),
    };
    *bytes.last_mut().unwrap() ^= 1;
    assert_ne!(stored["content_sha256"], digest(&bytes).unwrap());
    let other = serde_json::json!({"navigation": {}});
    for app in ["notes", "images", "list"] {
        for control in [None, Some(&other)] {
            let ledger = crate::compare_recorded_product(app, &product, &bytes, &stored, control);
            assert!(ledger.unwrap().is_none(), "{app}");
        }
    }
}

#[test]
fn device_identity_refuses_symbol_layout_and_payload_changes() {
    let before = format!("{MAP_HEADER}{MAIN_ROW}{ANON_ROWS}");
    for (case, after, change_bytes, messages) in [
        (
            "named-size",
            before.replace("0x4\t", "0x3\t"),
            false,
            &[
                "removed symbol _main (4 bytes",
                "added symbol _main (3 bytes",
            ][..],
        ),
        (
            "anonymous-size",
            before.replace("0x1004\t0x2", "0x1004\t0x3"),
            false,
            &[
                "removed anonymous label at 0x1004 (2 bytes",
                "added anonymous label at 0x1004 (3 bytes",
            ],
        ),
        (
            "anonymous-move",
            before.replace("0x1004\t", "0x1005\t"),
            false,
            &[
                "removed anonymous label at 0x1004 (2 bytes",
                "added anonymous label at 0x1005 (2 bytes",
            ],
        ),
        (
            "anonymous-added",
            format!("{before}0x1006\t0x2\t[  1] l008\n"),
            false,
            &["added anonymous label at 0x1006 (2 bytes, 1 entries)"],
        ),
        (
            "anonymous-removed",
            before.replace("0x1006\t0x2\t[  1] l007\n", ""),
            false,
            &["removed anonymous label at 0x1006 (2 bytes, 1 entries)"],
        ),
        (
            "changed-byte",
            before.clone(),
            true,
            &[
                "bytes differ outside source locations",
                "\"__TEXT,__text\": 1",
            ],
        ),
        (
            "changed-byte-and-renumbering",
            format!("{MAP_HEADER}{MAIN_ROW}{RENUMBERED_ROWS}"),
            true,
            &["removed symbol l003", "added symbol l019"],
        ),
        (
            "named-with-label-prefix",
            before.replace("l003", "l003_handler"),
            false,
            &[
                "added symbol l003_handler",
                "removed anonymous label at 0x1004",
            ],
        ),
    ] {
        let error = compare_synthetic(case, &before, &after, change_bytes).unwrap_err();
        eprintln!("{case}: {error}");
        assert!(
            messages.iter().all(|message| error.contains(message)),
            "{case}: {error}"
        );
    }
}

fn check_symbol_visits(
    before: &[Symbol<'_>],
    after: &[Symbol<'_>],
    content_identical: bool,
    passes: usize,
) -> Result<(), String> {
    let (mut control_visits, mut candidate_visits) = (0, 0);
    let started = Instant::now();
    let differences = symbol_differences(
        (0..passes)
            .flat_map(|_| before.iter().copied())
            .inspect(|_| control_visits += 1),
        (0..passes)
            .flat_map(|_| after.iter().copied())
            .inspect(|_| candidate_visits += 1),
        content_identical,
    );
    let elapsed = started.elapsed();
    assert!(differences.is_empty(), "{differences:?}");

    // Each side may account for its live rows once, including duplicates.
    let bound = (before.len(), after.len());
    eprintln!(
        "identical={content_identical}, bound={bound:?}, visits=({control_visits}, {candidate_visits}), elapsed={elapsed:?}"
    );
    if control_visits > bound.0 || candidate_visits > bound.1 {
        return Err(format!(
            "symbol visits ({control_visits}, {candidate_visits}) exceed {bound:?}"
        ));
    }
    Ok(())
}

#[test]
fn link_map_comparison_visits_each_live_row_once() {
    for size in [16, 128] {
        let map = |first_label| {
            let mut text = String::from(MAP_HEADER);
            for row in 0..size {
                let address = 0x1000 + row * 4;
                let name = if row % 2 == 0 {
                    format!("l{:03}", first_label + row)
                } else {
                    format!("_routine_{row}")
                };
                writeln!(text, "{address:#x}\t0x4\t[  1] {name}").unwrap();
            }
            text
        };
        let (before_map, after_map) = (map(1), map(1000));
        let before = symbols(before_map.as_bytes()).unwrap();
        let after = symbols(after_map.as_bytes()).unwrap();
        assert_eq!((before.len(), after.len()), (size, size));
        check_symbol_visits(&before, &after, true, 1).unwrap();
        check_symbol_visits(&before, &before, false, 1).unwrap();

        // A redundant pass on both maps preserves the result and must exceed the visit bound.
        let error = check_symbol_visits(&before, &after, true, 2).unwrap_err();
        assert_eq!(
            error,
            format!("symbol visits ({0}, {0}) exceed ({size}, {size})", size * 2)
        );
        eprintln!("redundant pass refused: {error}");
    }
}

#[test]
#[ignore = "links and strips a pair of device executables with the platform linker"]
fn device_linker_renumbers_a_live_label_when_a_dead_atom_precedes_it() {
    const LIVE: &str = "
.section __TEXT,__text,regular,pure_instructions
.globl _main
_main:
  adrp x8, Lvalue@PAGE
  ldr w0, [x8, Lvalue@PAGEOFF]
  ret
.section __DATA,__data
Lvalue:
  .long 12
.subsections_via_symbols
";
    const DEAD: &str = ".section __TEXT,__const\n  .long 34\n";
    let dir = exact_apple_tool::root().join("target/lane/renumbered-device");
    fs::create_dir_all(&dir).unwrap();
    for (name, prefix) in [("before", ""), ("after", DEAD)] {
        fs::write(dir.join("probe.s"), format!("{prefix}{LIVE}")).unwrap();
        let target = [
            "--sdk",
            "iphoneos",
            "clang",
            "-target",
            "arm64-apple-ios16.0",
        ];
        run(
            &dir,
            "xcrun",
            &[target.as_slice(), &["-c", "probe.s", "-o", "probe.o"]].concat(),
        );
        run(&dir, "xcrun", &["strip", "-x", "probe.o"]);
        let flags = format!("-Wl,-no_adhoc_codesign,-dead_strip,-map,{name}.map");
        run(
            &dir,
            "xcrun",
            &[target.as_slice(), &[&flags, "probe.o", "-o", name]].concat(),
        );
        run(&dir, "xcrun", &["strip", name]);
    }

    let (before_map, after_map) = (dir.join("before.map"), dir.join("after.map"));
    let label = |map: &Path, name: &[u8]| {
        let map = fs::read(map).unwrap();
        let row = symbols(&map)
            .unwrap()
            .into_iter()
            .find(|row| row.name == name)
            .unwrap();
        (row.address, row.size)
    };
    let location = label(&before_map, b"l001");
    assert_eq!(location, label(&after_map, b"l002"));
    let accepted = compare(
        Artifact {
            executable: &dir.join("before"),
            link_map: &before_map,
        },
        Artifact {
            executable: &dir.join("after"),
            link_map: &after_map,
        },
    )
    .unwrap();
    assert_eq!(accepted, "content-identical");
    eprintln!(
        "l001 -> l002, {:#x}, {} bytes: {accepted} (LC_UUID excluded)",
        location.0, location.1
    );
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

#[test]
fn paired_payload_failure_refuses_recording_even_with_growth_approval() {
    use crate::{finish_device_checks, record::Mode};

    let map = format!("{MAP_HEADER}{MAIN_ROW}{ANON_ROWS}");
    let failure = compare_synthetic("recording-refused-pair", &map, &map, true).unwrap_err();
    assert!(
        failure.contains("bytes differ outside source locations"),
        "{failure}"
    );
    let mode = Mode::parse(Some("Approved size change."), Some("hello"), &["hello"]).unwrap();
    let error = finish_device_checks(vec![failure], vec!["section ceiling".into()], mode, |_| {
        panic!("a failed paired payload comparison reached the recorder")
    })
    .unwrap_err();
    assert!(error
        .to_string()
        .contains("bytes differ outside source locations"));
}
