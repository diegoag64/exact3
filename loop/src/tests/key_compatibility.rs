use super::*;
use crate::tests::receipts::fixture;

#[test]
fn optimized_keys_equal_existing_receipts_for_every_fixture_unit() {
    let repo = fixture(true);
    repo.write("leaf-before.txt", "a sibling sorts before the directory\n");
    let original = repo.units_text();
    for (path, bytes) in [
        ("leaf/src/lib.rs", "working bytes\n"),
        ("leaf/new.txt", "untracked\n"),
        ("notes.md", "prose\n"),
    ] {
        repo.write(path, bytes);
        for staged in [false, true] {
            if staged {
                repo.command(&["git", "add", path]);
            }
            for dot in [false, true] {
                repo.write_units(&if dot {
                    original.replace("data/leaf.txt", ".")
                } else {
                    original.clone()
                });
                let trees = crate::gate::tree_id(repo.directory.path(), None).unwrap();
                let inputs = Inputs::load_with(
                    repo.directory.path(),
                    (&trees.0, &trees.1),
                    &BTreeSet::new(),
                    &Default::default(),
                    Instant::now() + std::time::Duration::from_secs(30),
                    "main",
                    &crate::work::Work::default(),
                )
                .unwrap();
                let units = Units::load(repo.directory.path(), None).unwrap();
                for unit in units.units.iter().filter(|u| u.gate()) {
                    let prose = |p: &str| p.ends_with(".md");
                    let mut parts = vec![
                        GATE_VERSION.into(),
                        "command".into(),
                        "tools".into(),
                        unit.budget_ms.unwrap().to_string(),
                    ];
                    for (path, entries) in &inputs.entries {
                        let values: Vec<_> = entries[..4]
                            .chunks(2)
                            .map(|e| {
                                if partial(path) {
                                    inputs
                                        .tables
                                        .get(&e[0])
                                        .and_then(|t| units.reads(unit, path, Some(t)))
                                        .map(|v| format!("{}{v}", e[1]))
                                } else {
                                    (control(path)
                                        || units.reads(unit, path, None).is_some()
                                        || units.undeclared(path, &prose))
                                    .then(|| format!("{e:?}"))
                                }
                            })
                            .collect();
                        if values.iter().any(Option::is_some) {
                            parts.push(format!("{path}{values:?}"));
                        }
                    }
                    let existing = digest(parts.iter().map(|p| p.as_bytes()));
                    assert_eq!(
                        inputs.key(&units, unit, "command", "tools", &prose).unwrap().hash,
                        existing,
                        "{path}, staged={staged}, dot={dot}, {}",
                        unit.id
                    );
                }
            }
        }
    }
}

const RECEIPTS: &str = include_str!("../receipt.rs");
const GATE: &str = include_str!("../gate.rs");
const UNITS: &str = include_str!("../units.rs");
const MEASURE: &str = include_str!("../measure.rs");
const LOCK: &str = include_str!("../lock.rs");

fn item<'a>(source: &'a str, marker: &str) -> &'a str {
    let hits: Vec<_> = source.match_indices(marker).collect();
    assert_eq!(hits.len(), 1, "expected one compatibility source item {marker:?}");
    let (start, _) = hits[0];
    let start = start + 1;
    if marker.starts_with("\nconst ") {
        return source[start..].lines().next().unwrap();
    }
    if let Some((indent, label)) = marker.split_once("// receipt compatibility: ") {
        let end = format!("{indent}// end receipt compatibility: {label}");
        let ends: Vec<_> = source.match_indices(&end).collect();
        assert_eq!(ends.len(), 1, "expected one end for {marker:?}");
        return &source[start..ends[0].0];
    }
    let indent = marker[1..].len() - marker[1..].trim_start().len();
    let end = format!("\n{}}}\n", " ".repeat(indent));
    let body = source[start..].split_once(&end).expect("source item has its closing brace").0;
    &source[start..start + body.len() + end.len() - 1]
}

fn compatibility_digest(receipts: &str, gate: &str, units: &str) -> String {
    digest(
        [
            (receipts, "\nfn key_hash("),
            (receipts, "\n    pub(crate) fn load_with("),
            (receipts, "\nconst CONTROL_PATHS:"),
            (receipts, "\n    fn input_parts("),
            (receipts, "\n    fn reading("),
            (receipts, "\n    pub(crate) fn reads("),
            (receipts, "\n    pub(crate) fn receipt_paths"),
            (receipts, "\n    pub(crate) fn command_packages"),
            (receipts, "\nfn cargo_packages("),
            (receipts, "\npub(crate) fn partial("),
            (units, "\n    pub(crate) fn selection_packages"),
            (units, "\n    pub(crate) fn undeclared("),
            (units, "\npub(crate) fn control("),
            (units, "\npub(crate) fn file_unit("),
            (units, "\n    pub(crate) fn reads_unit_file("),
            (LOCK, "\npub(crate) fn project("),
            (gate, "\npub(crate) fn text("),
            (gate, "\npub(crate) fn build_command("),
            (gate, "\npub(crate) fn prepare_part_only_builds("),
            (gate, "\n    fn read("),
            (gate, "\n        // receipt compatibility: command limits"),
            (gate, "\n        // receipt compatibility: processor confirmation"),
            (gate, "\n        // receipt compatibility: receipt admission"),
            (units, "\n    pub(crate) fn hard_over("),
            (MEASURE, "\npub(crate) fn reading("),
            (MEASURE, "\npub(crate) fn format_drift("),
        ]
        .map(|(source, marker)| item(source, marker).as_bytes()),
    )
}

fn check_compatibility(receipts: &str, gate: &str, units: &str) -> Result<(), String> {
    let after = receipts
        .split_once("\n// Receipt compatibility ")
        .ok_or("missing receipt compatibility record beside GATE_VERSION")?
        .1;
    let (version, expected) = after.lines().next().unwrap().split_once(' ').unwrap();
    let actual = compatibility_digest(receipts, gate, units);
    if version == GATE_VERSION && expected == actual {
        Ok(())
    } else {
        Err(format!("receipt compatibility changed; bump the version or, if behaviour is unchanged, restate the digest ({GATE_VERSION} {actual})"))
    }
}

#[test]
fn receipt_compatibility_is_guarded() {
    check_compatibility(RECEIPTS, GATE, UNITS).unwrap();
    for (receipts, gate, units) in [
        (
            RECEIPTS.replace("[GATE_VERSION, command", "[command, GATE_VERSION"),
            GATE.into(),
            UNITS.into(),
        ),
        (
            RECEIPTS.replace(
                "if values.iter().any(Option::is_some)",
                "if values.iter().all(Option::is_some)",
            ),
            GATE.into(),
            UNITS.into(),
        ),
        (
            RECEIPTS.into(),
            GATE.replace("if failure.is_none()", "if failure.is_some()"),
            UNITS.into(),
        ),
        (RECEIPTS.into(), GATE.into(), UNITS.replace("saturating_mul(10)", "saturating_mul(11)")),
    ] {
        let err = check_compatibility(&receipts, &gate, &units).unwrap_err();
        assert!(err.contains("bump the version or, if behaviour is unchanged, restate the digest"));
    }
    let reporting = GATE.replace("qualification-history-unavailable:", "history-unavailable:");
    assert_ne!(GATE, reporting);
    check_compatibility(RECEIPTS, &reporting, UNITS).unwrap();
}
