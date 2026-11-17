use super::*;

#[test]
fn rust_symbols_are_grouped_by_crate_in_either_mangling() {
    assert_eq!(
        rust_crate("__RNvNtCs1a2B_12exact_kernel4node3new"),
        Some("exact_kernel")
    );
    assert_eq!(
        rust_crate("__RINvNtCsddJKuop4qyB_4core3fmt5writeE"),
        Some("core")
    );
    assert_eq!(rust_crate("__RNCNvC5taffy7compute0"), Some("taffy"));
    assert_eq!(rust_crate("__ZN5alloc3vec3VecE"), Some("alloc"));
    assert_eq!(rust_crate("_$s10ExactHello5LabelC"), None);
}

#[test]
fn every_byte_of_the_map_reaches_a_group() {
    let map = b"# Object files:\n[  0] linker synthesized\n[  1] /tmp/ExactHello-1.o\n[  2] /t/libexact_apple_session.a(exact_apple_session.o)\n[  3] /sdk/libswiftCore.tbd\n# Symbols:\n# Address\tSize    \tFile  Name\n0x1000\t0x10\t[  2] __RNvCs1_12exact_kernel3new\n0x1010\t0x08\t[  2] literal string: \xff\n0x1018\t0x04\t[  1] _$s10ExactHello3AppC\n0x101C\t0x02\t[  3] _swift_retain\n0x101E\t0x02\t[  0] __mh_execute_header\n# Dead Stripped Symbols:\n#        \tSize    \tFile  Name\n<<dead>> \t0x80\t[  2] dead\n";
    let groups = of_link_map(map, 64).unwrap();
    assert_eq!(groups["rust:exact_kernel"], 16);
    assert_eq!(groups["rust-unnamed-data"], 8);
    assert_eq!(groups["swift:ExactHello"], 4);
    assert_eq!(groups["system-imports"], 2);
    assert_eq!(groups["linker-synthesized"], 2);
    assert_eq!(groups[UNOWNED], 32);
    assert_eq!(groups.values().sum::<u64>(), 64);
}

fn groups(rows: &[(&str, u64)]) -> Ledger {
    rows.iter()
        .map(|&(name, bytes)| (name.into(), bytes))
        .collect()
}

fn compare(recorded: &Ledger, measured: &Ledger) -> Vec<String> {
    check(
        "hello",
        measured,
        recorded,
        executable_bytes(measured),
        measured.values().sum(),
    )
}

#[test]
fn any_named_code_growth_fails_even_if_the_total_is_unchanged() {
    let recorded = groups(&[("small", 100), ("large", 30_050)]);
    let measured = groups(&[("small", 101), ("large", 30_049)]);
    let failures = compare(&recorded, &measured);
    assert_eq!(failures.len(), 1);
    assert!(failures[0].contains("difference +1 bytes"));
}

#[test]
fn shrinking_and_disappearing_groups_pass() {
    let recorded = groups(&[("smaller", 1000), ("gone", 500)]);
    assert!(compare(&recorded, &groups(&[("smaller", 1)])).is_empty());
    assert!(compare(&recorded, &Ledger::new()).is_empty());
}

#[test]
fn an_unrecorded_group_fails_even_with_zero_bytes() {
    for bytes in [0, 3] {
        let measured = groups(&[("rust:never_recorded", bytes)]);
        let failures = compare(&Ledger::new(), &measured);
        assert_eq!(failures.len(), 1);
        assert!(failures[0].contains("rust:never_recorded: unrecorded group"));
        assert!(table("hello", &measured).contains(&format!("\"rust:never_recorded\" = {bytes}")));
    }
}

#[test]
fn attribution_must_sum_to_the_measured_totals() {
    let measured = groups(&[("code", 1000), ("resource:plan", 20)]);
    assert!(check("hello", &measured, &measured, 1000, 1020).is_empty());
    for (executable, bundle) in [(999, 1020), (1000, 1021)] {
        let failures = check("hello", &measured, &measured, executable, bundle);
        assert_eq!(failures.len(), 1);
        assert!(failures[0].contains("fix the attribution"));
    }
}

#[test]
fn residual_header_growth_with_an_unchanged_total_is_informational() {
    let recorded = groups(&[("rust:code", 4000), (UNOWNED, 1000)]);
    let measured = groups(&[("rust:code", 2023), (UNOWNED, 2977)]);
    assert!(compare(&recorded, &measured).is_empty());
    let increased_code = groups(&[("rust:code", 4001), (UNOWNED, 999)]);
    assert!(!compare(&recorded, &increased_code).is_empty());
}

#[test]
fn generated_source_paths_have_a_named_ceiling() {
    let map = |padding: &str| {
        let mut text = "# Object files:\n[  2] /lib/catalogue.a(rust.o)\n# Symbols:\n".to_string();
        for (crate_name, file) in [("kernel", "schema"), ("plan", "format")] {
            let path = format!("exact3/generated/{crate_name}/{padding}{file}.rs");
            text += &format!(
                "0x1000\t0x{:x}\t[  2] literal string: {path}\n",
                path.len() + 1
            );
        }
        text += "0x1100\t0x10\t[  2] literal string: ordinary app data\n";
        text
    };
    let recorded = of_link_map(map("").as_bytes(), 4096).unwrap();
    let measured = of_link_map(map("abc").as_bytes(), 4096).unwrap();
    let failures = compare(&recorded, &measured);
    assert!(failures
        .iter()
        .any(|f| f.contains("build-source-paths") && f.contains("+6 bytes")));
    assert_eq!(
        measured["build-source-paths"] - recorded["build-source-paths"],
        6
    );
    assert_eq!(measured["rust-unnamed-data"], 16);
    let mut seed = measured.clone();
    *seed.get_mut("rust-unnamed-data").unwrap() += 1;
    *seed.get_mut(UNOWNED).unwrap() -= 1;
    assert!(compare(&recorded, &seed)
        .iter()
        .any(|f| f.contains("rust-unnamed-data") && f.contains("+1 bytes")));
    assert_eq!(seed.values().sum::<u64>(), 4096);
}

#[test]
fn stable_generated_source_names_reach_the_path_group() {
    assert_eq!(
        group(
            "literal string: exact3/generated/exact-kernel/schema.rs",
            "/lib/catalogue.a(rust.o)"
        ),
        BUILD_PATHS
    );
}

#[test]
fn vector_archive_bytes_have_their_own_group() {
    let map = b"# Object files:\n[ 1] libExactVectors.a(VectorRecord.o)\n# Symbols:\n0x0\t0x10\t[ 1] _vector_decode\n";
    let actual = super::of_link_map(map, 16).unwrap();
    assert_eq!(actual.get("swift:ExactVectors"), Some(&16));
    assert!(!actual.contains_key("rust-unnamed-data"));
}
