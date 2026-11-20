use super::*;

#[test]
fn seeded_duplicate_literal_test_id_is_ambiguous() {
    let text = "component App\n  view\n    column\n      text \"First\" testId=\"target\" opacity=1\n      text \"Second\" testId=\"target\" opacity=1\n";
    let result = apply(text, "target", "opacity", "0.5");
    assert!(
        matches!(&result, Err(Refusal::Target(message)) if message.contains("ambiguous")),
        "{result:?}"
    );
}
#[test]
fn seeded_two_literal_inverses_restore_each_saved_preimage() {
    let original = "component App\r\n  view\r\n    column testId=\"target\" gap=8.0\r\n      text \"A\"\r\n      text \"B\"\r\n";
    let set = |text: &str, value: &str| apply(text, "target", "gap", value).unwrap().0;
    let first = set(original, "16.00");
    let second = set(&first, "24");
    let undo_second = set(&second, "16.00");
    let undo_first = set(&undo_second, "8.0");
    assert_eq!(undo_second, first);
    assert_eq!(undo_first, original);
    assert!(first.contains("gap=16.00\r\n"));
    assert!(set(original, "+.5").contains("gap=0.5\r\n"));
}

#[test]
fn insertion_and_replacement_preserve_the_authored_header() {
    let before = "component App\r\n  view\r\n    text \"é\" testId=\"target\" // comment\r\n";
    let expected = |value: &str| {
        format!(
        "component App\r\n  view\r\n    text \"é\" testId=\"target\" font-size=\"{value}\" // comment\r\n"
    )
    };
    let (inserted, diff) = apply(before, "target", "font-size", "20px").unwrap();
    assert_eq!(inserted, expected("20px"));
    assert_eq!(diff.len(), 2);
    let (replaced, _) = apply(&inserted, "target", "font-size", "21px").unwrap();
    assert_eq!(replaced, expected("21px"));
    let formatted = contract_syntax::fmt::format(&replaced).unwrap();
    assert!(contract_syntax::parse(&formatted).is_ok());
}

#[test]
fn typed_values_refuse_wrong_kinds_and_keep_bound_values() {
    let before =
        "component App\n  view\n    text \"A\" testId=\"target\" color=\"control.accent\"\n";
    for (property, value) in [
        ("opacity", "20px"),
        ("box-shadow", "2px malformed"),
        ("color", "control.accent"),
    ] {
        let refused = apply(before, "target", property, value).unwrap_err();
        assert!(matches!(&refused, Refusal::Type(message) if message.contains(property)));
    }
    let refused = apply(before, "target", "color", "#245f93").unwrap_err();
    assert!(matches!(&refused, Refusal::Target(message) if message.contains("set-token")));
}
