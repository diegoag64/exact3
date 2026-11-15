use super::*;

#[test]
fn schema_owns_tiering_and_debug_fields() {
    assert_eq!(Kind::Layout.tier(), Tier::Nothing);
    assert_eq!(Kind::Paint.tier(), Tier::Layer);
    assert_eq!(Kind::Text.tier(), Tier::View);
    let node = Node {
        node: 7,
        ..Node::default()
    };
    assert_eq!(serde_json::to_value(node).unwrap()["node"], 7);
    assert!(C_HEADER.contains("uint64_t session;"));
    assert!(SWIFT.contains("raw.pointee.session"));
}

#[test]
fn snapshots_refuse_wrong_order_session_and_generation() {
    let revision = Revision {
        header: Header {
            schema: SCHEMA,
            session: 4,
            generation: 2,
            sequence: 8,
            base: 7,
            ..Header::default()
        },
        nodes: vec![],
        utf8: vec![],
    };
    assert!(revision.follows(4, 2, 7));
    assert!(!revision.follows(5, 2, 7));
    assert!(!revision.follows(4, 1, 7));
    assert!(!revision.follows(4, 2, 6));
    assert!(!revision.follows(4, 2, u64::MAX));
}
