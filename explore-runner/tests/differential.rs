use exact_explore_runner::differential::{Report, Snapshot};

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
        );
        assert!(!report.clean());
    }
}
