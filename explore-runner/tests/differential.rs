use exact_explore_runner::differential::{Report, Snapshot};

#[test]
fn exempted_schedule_still_refuses_an_unrelated_difference() {
    let expected = Snapshot::from([
        ("verdict".into(), "Consumed".into()),
        ("slot/count".into(), "0".into()),
    ]);
    let actual = Snapshot::from([
        ("verdict".into(), "Accepted".into()),
        ("slot/count".into(), "1".into()),
    ]);
    let mut report = Report::default();
    report.compare(&actual, &expected, "refused reply", &["verdict".into()]);
    assert!(report.allowed.contains_key("verdict"));
    assert!(report.defects.contains_key("slot/count"));
    assert!(!report.clean());
}

#[test]
fn releases_compare_method_url_and_body_instead_of_ticket_numbers() {
    use exact_explore_runner::differential::RequestDescription;
    let request = RequestDescription {
        method: "POST".into(),
        url: "https://example.test/item".into(),
        headers: vec![("X-Test".into(), "one".into())],
        body: b"one".to_vec(),
    };
    for i in 0..4 {
        let mut seeded = request.clone();
        match i {
            0 => seeded.method = "GET".into(),
            1 => seeded.url.push_str("/wrong"),
            2 => seeded.body = b"two".to_vec(),
            _ => seeded.headers.clear(),
        }
        let mut report = Report::default();
        report.compare(
            &Snapshot::from([("released".into(), format!("{seeded:?}"))]),
            &Snapshot::from([("released".into(), format!("{request:?}"))]),
            "release",
            &[],
        );
        assert!(!report.clean());
    }
}
