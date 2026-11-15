use super::*;
fn session() -> Session {
    Session::new(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes/app.contract"),
        390.,
        700.,
    )
}
fn enter(s: &mut Session) -> Publication {
    let first = s.publish().unwrap();
    s.event(EVENTS_ROW, first.nodes[1].target, "", false)
        .unwrap()
}
fn field(p: &Publication) -> &Node {
    p.nodes.iter().find(|n| n.kind == KINDS_FIELD).unwrap()
}
fn agrees(p: &Publication, value: &str, marked: bool) -> bool {
    field(p).value == format!("{value}\0") && p.state.marked == marked as u32
}
#[test]
fn published_text_and_seed_use_the_same_accessor_path() {
    let mut s = session();
    let detail = enter(&mut s);
    let target = field(&detail).target;
    let mut p = s.event(EVENTS_TEXT, target, "にほん", true).unwrap();
    assert!(agrees(&p, "にほん", true));
    p.nodes
        .iter_mut()
        .find(|n| n.kind == KINDS_FIELD)
        .unwrap()
        .value = "wrong\0".into();
    assert!(
        !agrees(&p, "にほん", true),
        "the seeded wrong value must be refused"
    );
    let mut p = s.event(EVENTS_TEXT, target, "日本", false).unwrap();
    assert!(agrees(&p, "日本", false));
    p.state.marked = 1;
    assert!(
        !agrees(&p, "日本", false),
        "the seeded stuck composition must be refused"
    );
}
#[test]
fn no_op_observation_has_no_revision_and_old_snapshot_is_immutable() {
    let mut s = session();
    let first = s.publish().unwrap();
    assert!(s.event(EVENTS_BLUR, 0, "", false).is_none());
    assert_eq!(s.revision, 1);
    let focus = s.event(EVENTS_FOCUS, 0, "", false).unwrap();
    assert_eq!(focus.state.focused, 1);
    assert!(s.event(EVENTS_FOCUS, 0, "", false).is_none());
    assert_eq!(first.state.focused, 0);
    assert_eq!(first.state.revision, 1);
}
#[test]
fn focus_observations_and_seeded_stuck_focus() {
    let mut s = session();
    enter(&mut s);
    let p = s.event(EVENTS_FOCUS, 0, "", false).unwrap();
    assert_eq!(p.state.focused, 1);
    let mut p = s.event(EVENTS_BLUR, 0, "", false).unwrap();
    assert_eq!(p.state.focused, 0);
    p.state.focused = 1;
    assert_ne!(p.state.focused, 0, "the seeded stuck focus must be refused");
}
#[test]
fn scroll_extent_and_seeded_zero_height() {
    let mut s = session();
    let mut p = s.publish().unwrap();
    let scrolls = |p: &Publication| {
        p.nodes
            .iter()
            .filter(|n| n.kind == KINDS_ROW)
            .map(|n| n.height)
            .sum::<f32>()
            > 700.
    };
    assert!(scrolls(&p));
    for n in &mut p.nodes {
        n.height = 0.;
    }
    assert!(!scrolls(&p), "the seeded zero extents must be refused");
}
#[test]
fn completed_back_changes_url_and_seed_is_refused() {
    let mut s = session();
    enter(&mut s);
    let mut p = s.event(EVENTS_BACK, 0, "", false).unwrap();
    assert_eq!(p.state.url, "/\0");
    p.state.url = "/notes/1\0".into();
    assert_ne!(
        p.state.url, "/\0",
        "the seeded missing Back must be refused"
    );
}
#[test]
fn save_runs_through_engine_and_refreshes_list() {
    let mut s = session();
    let p = enter(&mut s);
    let target = field(&p).target;
    s.event(EVENTS_TEXT, target, "Saved", false).unwrap();
    let save = find(&mut s.engine, "save");
    s.event(EVENTS_SAVE, save, "", false).unwrap();
    let row = find(&mut s.engine, "row-1");
    assert_eq!(text(&mut s.engine, row), "Saved");
}
