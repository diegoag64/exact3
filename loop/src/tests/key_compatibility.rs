use super::*;
use crate::tests::receipts::fixture;

#[test]
fn optimized_keys_equal_existing_receipts_for_every_fixture_unit() {
    let repo = fixture(true);
    repo.write("leaf-before.txt", "a sibling sorts before the directory\n");
    let original =
        std::fs::read_to_string(repo.directory.path().join("loop/tables/units.toml")).unwrap();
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
                repo.write(
                    "loop/tables/units.toml",
                    &if dot { original.replace("data/leaf.txt", ".") } else { original.clone() },
                );
                let trees = crate::gate::tree_id(repo.directory.path(), None).unwrap();
                let inputs = Inputs::load(
                    repo.directory.path(),
                    &trees,
                    Instant::now() + std::time::Duration::from_secs(30),
                    "main",
                )
                .unwrap();
                let units = Units::load(repo.directory.path(), None).unwrap();
                for unit in units.units.iter().filter(|u| u.gate()) {
                    let prose = |p: &str| p.ends_with(".md");
                    let mut parts = vec![
                        "unit-inputs-v6".into(),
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
                        inputs.key(&units, unit, "command", "tools", &prose),
                        existing,
                        "{path}, staged={staged}, dot={dot}, {}",
                        unit.id
                    );
                }
            }
        }
    }
}
