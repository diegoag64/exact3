#[path = "../image_body.rs"]
mod image_body;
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
