use super::*;

fn entry(original: &Entry) -> Entry {
    Entry {
        id: original.id,
        layer: original.layer,
        rule: original.rule,
        input: original.input,
        record: original.record,
        repaired: original.repaired,
    }
}

fn refused(entry: &Entry, message: &str) {
    let failures = check_entries(std::slice::from_ref(entry));
    assert!(failures.iter().any(|f| f.contains(message)), "{failures:?}");
    println!("seed refused: {}", failures.join("; "));
}

#[test]
fn seeded_fixture_coverage() {
    let mut mutant = entry(&ENTRIES[0]);
    assert!(check_entries(std::slice::from_ref(&mutant)).is_empty());
    mutant.input = &[];
    refused(&mutant, "no input fixture; add input/");
    mutant.input = ENTRIES[0].input;
    mutant.record = "";
    refused(&mutant, "record.json is not a record");
}

#[test]
fn seeded_record_and_fix() {
    let original = &ENTRIES[0];
    assert!(check_entries(std::slice::from_ref(original)).is_empty());
    let mut record = original.diagnostic().unwrap();
    record.id = "missing.id".into();
    let json = Box::leak(serde_json::to_string(&record).unwrap().into_boxed_str());
    let mut mutant = entry(original);
    mutant.record = json;
    refused(&mutant, "record's id, class, severity or doc disagrees");
    record = original.diagnostic().unwrap();
    record.fixes.clear();
    let json = Box::leak(serde_json::to_string(&record).unwrap().into_boxed_str());
    mutant.record = json;
    refused(&mutant, "record carries no fix (P13)");
}

#[test]
fn seeded_machine_repair() {
    let original = ENTRIES.iter().find(|e| !e.repaired.is_empty()).unwrap();
    assert!(check_entries(std::slice::from_ref(original)).is_empty());
    let mut mutant = entry(original);
    let mut record = original.diagnostic().unwrap();
    let Action::Command { argv } = &mut record.fixes[0].action else {
        panic!("expected command fix")
    };
    argv.push("wrong-repair".into());
    mutant.record = Box::leak(serde_json::to_string(&record).unwrap().into_boxed_str());
    refused(&mutant, "but repaired/ holds");
}
