use exact_session::authored::Sources;

#[test]
fn a_checkout_pin_is_outside_the_session_authored_sources() {
    let app = tempfile::tempdir().unwrap();
    let entry = app.path().join("app.contract");
    let fixture =
        include_str!("../../contract/cli/tests/fixtures/standard_modules/clipboard.contract");
    std::fs::write(&entry, fixture).unwrap();
    let graph = contract::source_graph(&entry);
    assert!(graph.errors.is_empty(), "{:?}", graph.errors);
    let pin = graph
        .sources
        .iter()
        .find(|source| matches!(source.origin, contract::Origin::Pinned(_)))
        .expect("clipboard declaration resolved through the pin");
    assert!(!pin.path.starts_with(app.path()));
    let sources = Sources::read(app.path()).unwrap();
    assert_eq!(sources.text("app.contract"), Some(fixture));
    assert!(sources.name_at(&pin.path).is_none());
}
