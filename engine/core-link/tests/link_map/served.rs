//! Each origin and served host, built as a product builds and opened with the collection
//! links its plan's census emits, links no entry its declaration does not use: a flat served
//! product and both Notebook origin products link none of the mapped decoder, the extended
//! window checks, the reply-position conversion or the development host's resolution of
//! entries from the plan; a product with a mapped field links the decoder.
use super::*;

const ORIGIN: &str = "engine/interim/origin/tests/fixtures";

// Stripped Linux x86_64 release builds at f81db73708cc, using the same two examples.
const SIZE_CONTROLS: [(&str, u64, u64); 2] = [
    ("hello-session-host", 7_317_016, 0),
    ("flat-served-host", 8_710_200, 512),
];

fn excess_size(name: &str, bytes: u64) -> Option<String> {
    let &(_, base, allowance) = SIZE_CONTROLS.iter().find(|&(host, _, _)| *host == name)?;
    let growth = i128::from(bytes) - i128::from(base);
    println!("{name}: {bytes} B against {base} B ({growth:+} B, allowed {allowance} B)");
    (bytes > base + allowance)
        .then(|| format!("{name} grew by {growth} B, over its allowance of {allowance} B"))
}

#[test]
fn stripped_size_check_refuses_one_byte_over_each_allowance() {
    for (name, base, allowance) in SIZE_CONTROLS {
        assert_eq!(excess_size(name, base - 1), None);
        assert_eq!(excess_size(name, base + allowance), None);
        let growth = allowance + 1;
        assert_eq!(
            excess_size(name, base + growth),
            Some(format!(
                "{name} grew by {growth} B, over its allowance of {allowance} B"
            ))
        );
    }
}

/// The decoder of a reply with mapped fields.
fn mapped_decoder(section: &Section) -> bool {
    section.of(&["exact_core_fetch", "decode_bound_mapped"])
        || section.of(&["exact_core_fetch", "select", "bound", "fields"])
        || section.of(&["exact_engine_origin", "served"]) && section.names_item("decode_mapped")
}

/// The extended window checks, the reply-position conversion and the development host's
/// resolution of entries from the plan.
fn unselected(section: &Section) -> bool {
    section.of(&["exact_runner", "runner", "origin", "answers"])
        && ["validate_extended", "base_extended"]
            .iter()
            .any(|name| section.names_item(name))
        || section.of(&["exact_collection_api", "source"])
            && ["served_window", "with_served_position"]
                .iter()
                .any(|name| section.names_item(name))
        || section.of(&["exact_engine_origin"]) && section.names_item("for_plan")
}

#[test]
fn the_checks_name_the_entries_only_a_served_form_links() {
    let section = |path: &[&str], name: &str| Section {
        path: path.iter().map(|segment| segment.to_string()).collect(),
        object: path[0].to_owned(),
        name: name.to_owned(),
        size: 4,
    };
    let fields = section(&["exact_core_fetch", "select", "bound", "fields"], "_RNv");
    assert!(mapped_decoder(&fields) && !unselected(&fields));
    let window = section(
        &["exact_collection_api", "source"],
        "_RNvMs_Cs1_4Plan13served_window",
    );
    assert!(unselected(&window) && !mapped_decoder(&window));
    let resolve = section(
        &["exact_engine_origin", "links"],
        "_RNvMs_Cs1_15CollectionLinks8for_plan",
    );
    assert!(unselected(&resolve));
    let flat = section(
        &["exact_collection_api", "source"],
        "_RNvMs_Cs1_4Plan12convert_flat",
    );
    assert!(!unselected(&flat) && !mapped_decoder(&flat));
}

#[test]
#[ignore = "builds release products and reads the system linker's map"]
fn served_products_link_the_mapped_decoder_only_when_selected() {
    let root = workspace();
    let linux_sizes = cfg!(all(target_os = "linux", target_arch = "x86_64"));
    let mut over_size = Vec::new();
    if linux_sizes {
        let hello = contract::compile_path(&root.join("apps/hello/app.contract"))
            .unwrap()
            .encode();
        let (_, bytes) = measured_product_in("exact-engine-origin", "hello-session-host", &hello);
        over_size.extend(excess_size("hello-session-host", bytes));
    }
    let notebook = root.join("apps/notebook/app.contract");
    let cases = [
        (
            "flat-served-host",
            root.join("session/tests/fixtures/served-products/app.contract"),
            "flat_served.expr",
            false,
            false,
        ),
        (
            "mapped-served-host",
            root.join(ORIGIN).join("mapped_served.contract"),
            "mapped_served.expr",
            true,
            false,
        ),
        (
            "notebook-origin-host",
            notebook.clone(),
            "notebook_origin.expr",
            false,
            false,
        ),
        (
            "notebook-origin-styled-host",
            notebook,
            "notebook_origin.expr",
            false,
            false,
        ),
        (
            "notebook-projected-host",
            root.join(ORIGIN).join("notebook_projected.contract"),
            "notebook_projected.expr",
            false,
            true,
        ),
    ];
    let projected_entries: &[(&[&str], &str)] = &[
        (
            &["exact_runner", "runner", "origin", "fold"],
            "apply_projected",
        ),
        (
            &["exact_runner", "runner", "origin", "answers"],
            "projected_window_fits",
        ),
        (
            &["exact_runner", "runner", "origin", "answers"],
            "projected_base",
        ),
        (&["exact_collection_api", "origin"], "advance_projected"),
    ];
    for (name, source, links, mapped, projected) in cases {
        let compiled = contract::compile_path_collection_mapped(&source).unwrap();
        let generated = exact_core_link::emit_collection(&compiled.plan);
        assert_eq!(
            generated,
            std::fs::read_to_string(root.join(ORIGIN).join(links))
                .unwrap()
                .trim()
        );
        let (map, bytes) = measured_product_in("exact-engine-origin", name, &compiled.envelope);
        if linux_sizes {
            over_size.extend(excess_size(name, bytes));
        }
        let decoder = map.sections.iter().any(mapped_decoder);
        assert_eq!(decoder, mapped, "{name}: mapped reply decoder");
        let linked: Vec<_> = (map.sections.iter())
            .filter(|section| unselected(section))
            .map(|section| &section.name)
            .collect();
        assert!(linked.is_empty(), "{name}: unselected entries {linked:?}");
        for &(path, entry) in projected_entries {
            let linked = map
                .sections
                .iter()
                .any(|s| s.of(path) && s.names_item(entry));
            assert_eq!(linked, projected, "{name}: projected entry {entry}");
        }
    }
    assert!(over_size.is_empty(), "{over_size:#?}");
}
