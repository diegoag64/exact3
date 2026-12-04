use super::emit;

#[test]
fn accessible_lists_select_row_pairs_without_affecting_other_accessible_apps() {
    let (_, list) = emit(&["lists"], true).unwrap();
    assert!(list.contains("exact_links_accessibility_row_pairs(links)"));
    let (_, routed) = emit(&["router"], true).unwrap();
    assert!(routed.contains("exact_links_accessibility_receipts(links)"));
    let (_, walk) = emit(&[], true).unwrap();
    assert!(walk.contains("exact_links_accessibility_walk(links)"));
}

#[test]
fn list_rows_are_selected_after_every_other_link() {
    // Every core row selects receipts; the list row's row-pair publisher is selected last.
    let order = |swift: &str, names: &[&str]| -> Vec<usize> {
        names
            .iter()
            .map(|name| {
                swift
                    .find(&format!("    exact_links_{name}(links)\n"))
                    .unwrap_or_else(|| panic!("{name} not selected: {swift}"))
            })
            .collect()
    };
    for accessible in [false, true] {
        let (_, swift) = emit(
            &["router", "lists", "list_seek", "format", "keyframes"],
            accessible,
        )
        .unwrap();
        let at = order(
            &swift,
            &["router", "format", "keyframes", "lists", "list_seek"],
        );
        assert!(at.windows(2).all(|w| w[0] < w[1]), "{swift}");
    }
    // A product with no list keeps the table's order.
    let (_, plain) = emit(&["router", "format", "keyframes"], false).unwrap();
    let at = order(&plain, &["router", "format", "keyframes"]);
    assert!(at.windows(2).all(|w| w[0] < w[1]), "{plain}");
}
