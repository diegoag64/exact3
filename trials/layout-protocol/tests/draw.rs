use std::path::Path;
#[test]
fn seeded_draw_reproduces_the_published_pool() {
    let root = Path::new("../..");
    let published: serde_json::Value = serde_json::from_str(include_str!("../draw.json")).unwrap();
    assert_eq!(layout_protocol::draw::draw(root).unwrap(), published);
    let mut wrong = published.clone();
    wrong["draw"].as_array_mut().unwrap().swap(0, 1);
    assert_ne!(layout_protocol::draw::draw(root).unwrap(), wrong);
}
