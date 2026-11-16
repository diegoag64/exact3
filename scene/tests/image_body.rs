#[path = "../image_body.rs"]
mod image_body;
#[test]
fn seeded_missing_or_duplicate_algorithm_anchors_are_refused() {
    let source = include_str!("../src/lib.rs");
    assert!(image_body::body(source).unwrap().contains("pub struct Tables"));
    for anchor in ["/// A side table's rows by key", "#[cfg(test)]\nmod tests;"] {
        for seed in [source.replace(anchor, ""), source.replace(anchor, &anchor.repeat(2))] {
            assert!(image_body::body(&seed).unwrap_err().contains("restore exactly one"));
        }
    }
}

#[test]
fn seeded_colour_projection_hook_refuses_missing_and_duplicate_anchors() {
    let source = include_str!("../src/paint.rs");
    assert!(image_body::paint(source).unwrap().contains("pub(crate) fn pair("));
    for seed in
        [source.replace("fn pair(", "fn missing("), source.replace("fn pair(", "fn pair(fn pair(")]
    {
        assert!(image_body::paint(&seed).unwrap_err().contains("exactly once"));
    }
}
