#[test]
fn seeded_intl_static_global_member_is_a_reference() {
    assert!(super::detect_uses_intl(
        "globalThis.Intl.DateTimeFormat().format(1)"
    ));
    assert!(!super::detect_uses_intl("const obj = {}; obj.Intl;"));
}
