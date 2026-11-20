use super::*;
#[test]
fn changed_ranges_cover_replacements_insertions_deletions_and_unicode() {
    for (before, after, range) in [
        ("a\n0.4\n", "a\n0.6\n", [2, 3, 2, 4]),
        ("a", "ab", [1, 2, 1, 2]),
        ("ab", "a", [1, 2, 1, 3]),
        ("é", "ê", [1, 1, 1, 3]),
        ("a\nb", "a\nx\nb", [2, 1, 2, 1]),
    ] {
        assert_eq!(
            BuildInput::changed("app.contract", before, after)
                .unwrap()
                .range,
            Some(range)
        );
    }
    assert_eq!(BuildInput::changed("app.contract", "same", "same"), None);
}
#[test]
fn seeded_wrong_input_is_refused_by_the_build_acceptance() {
    let mut record = launched("web/publication".into(), "a".repeat(64));
    edited(
        &mut record,
        "b".repeat(64),
        BuildInput::changed("app.contract", "opacity=0.4", "opacity=0.6"),
        false,
    );
    let accepts = |r: &BuildRecord| {
        r.steps[0]
            .inputs
            .iter()
            .any(|i| i.file == "app.contract" && i.range == Some([1, 11, 1, 12]))
    };
    assert!(accepts(&record));
    record.steps[0].inputs[0].file = "app.forma".into();
    assert!(!accepts(&record));
}
