//! LLP 1187 §3 and §8. The hourly instrument takes readings without judging them.
#[path = "../../measurements/admission.rs"]
mod judge;

const RECORD: &str = include_str!("../admission.tsv");

#[test]
fn admission_record_has_three_complete_processes() {
    let found = judge::findings(RECORD);
    let unread: Vec<_> = found.iter().filter(|f| f.ends_with("unread")).collect();
    assert!(unread.is_empty(), "{unread:?}");
}

#[test]
fn admission_bars() {
    let failures = judge::findings(RECORD);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
