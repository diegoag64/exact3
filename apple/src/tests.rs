use super::*;

fn hello(id: u64) -> Session {
    hello_at(id, 390., 700., 17.)
}

fn hello_at(id: u64, width: f32, height: f32, font: f32) -> Session {
    let plan = contract::compile("component Hello\n  view\n    text \"Hello world\"\n").unwrap();
    Session::boot(
        &plan.encode(),
        id,
        width,
        height,
        font,
        Box::new(exact_kernel::MonospaceMeasurer::default()),
    )
    .unwrap()
}

fn frames(revision: &Revision) -> Vec<[f32; 4]> {
    revision
        .nodes
        .iter()
        .map(|n| [n.x, n.y, n.width, n.height])
        .collect()
}

/// Whether a consumer holding `held` applies `next`.
fn follows(held: &Revision, next: &Revision) -> bool {
    let mut consumer = exact_scene::Snapshot::default();
    consumer.apply(held).is_ok() && consumer.apply(next).is_ok()
}

#[test]
fn a_resized_session_publishes_the_kernels_layout_at_the_new_viewport() {
    let mut session = hello(5);
    let first = session.take().unwrap();
    session.resize(60., 500., 17.).unwrap();
    let second = session.take().unwrap();
    assert!(follows(&first, &second));
    let booted = hello_at(6, 60., 500., 17.).take().unwrap();
    assert_eq!(frames(&second), frames(&booted));
    assert_ne!(frames(&second), frames(&first));
    session.resize(60., 500., 23.).unwrap();
    let third = session.take().unwrap();
    assert!(follows(&second, &third));
    let booted = hello_at(7, 60., 500., 23.).take().unwrap();
    assert_eq!(frames(&third), frames(&booted));
    assert_ne!(frames(&third), frames(&second));
}

#[test]
fn an_untaken_revision_is_replaced_and_still_follows_the_last_taken() {
    let mut session = hello(8);
    let first = session.take().unwrap();
    session.resize(200., 500., 17.).unwrap();
    session.resize(300., 500., 17.).unwrap();
    let latest = session.take().unwrap();
    assert!(follows(&first, &latest));
    assert_eq!(
        frames(&latest),
        frames(&hello_at(9, 300., 500., 17.).take().unwrap())
    );
    assert!(session.take().is_none());
}

#[test]
fn an_invalid_resize_is_refused_and_publishes_nothing() {
    let mut session = hello(10);
    session.take();
    assert!(session.resize(f32::NAN, 500., 17.).is_err());
    assert!(session.resize(300., 500., 0.).is_err());
    assert!(session.take().is_none());
    let raw = Box::into_raw(Box::new(session)).cast();
    unsafe {
        assert!(!exact_session_resize(raw, -1., 500., 17.));
        let mut len = 0;
        let error = slice::from_raw_parts(exact_session_error(raw, &mut len), len);
        assert!(std::str::from_utf8(error)
            .unwrap()
            .contains("positive finite"));
        assert!(exact_session_resize(raw, 300., 500., 17.));
        let revision = exact_session_take(raw);
        assert_eq!((*exact_revision_header(revision)).revision, 2);
        exact_revision_release(revision);
        exact_session_free(raw);
    }
}

#[test]
fn two_sessions_have_independent_owned_snapshots() {
    let mut first = hello(1);
    let mut second = hello(2);
    let snapshot = first.take().unwrap();
    assert!(first.take().is_none());
    drop(first);
    let other = second.take().unwrap();
    assert_eq!(snapshot.utf8, b"Hello world");
    assert_eq!(other.utf8, snapshot.utf8);
    assert_ne!(other.header.session, snapshot.header.session);
    assert!(second.open("exact3:///"));
    assert!(second.take().is_none());
}

#[test]
fn unknown_location_names_its_fix_and_changes_no_revision() {
    let mut session = hello(3);
    session.take();
    assert!(!session.open("exact3:///missing"));
    assert!(session.error.contains("exact3:///missing"));
    assert!(session.error.contains("open exact3:///"));
    assert!(session.take().is_none());
}

#[test]
fn invalid_boot_is_refused_before_a_scene_is_published() {
    assert!(Session::boot(
        b"bad",
        1,
        390.,
        700.,
        17.,
        Box::new(exact_kernel::MonospaceMeasurer::default())
    )
    .is_err());
    assert!(Session::boot(
        b"bad",
        1,
        f32::NAN,
        700.,
        17.,
        Box::new(exact_kernel::MonospaceMeasurer::default())
    )
    .is_err());
}

#[test]
fn c_revision_outlives_its_session_until_release() {
    let raw = Box::into_raw(Box::new(hello(4))).cast();
    unsafe {
        let revision = exact_session_take(raw);
        assert!(!revision.is_null());
        exact_session_free(raw);
        let header = &*exact_revision_header(revision);
        assert_eq!(header.session, 4);
        let mut count = 0;
        assert!(!exact_revision_rows(revision, Array::Nodes as u32, &mut count).is_null());
        assert_eq!(count, 1);
        let text = &*exact_revision_rows(revision, Array::Texts as u32, &mut count)
            .cast::<exact_scene::Text>();
        assert_eq!(count, 1);
        let utf8 = exact_revision_rows(revision, Array::Utf8 as u32, &mut count).cast::<u8>();
        let utf8 = utf8.add(text.text_offset as usize);
        assert_eq!(
            slice::from_raw_parts(utf8, text.text_count as usize),
            b"Hello world"
        );
        assert!(
            exact_revision_rows(revision, Array::Fonts as u32, &mut count).is_null() || count == 0
        );
        assert!(exact_revision_rows(revision, 99, &mut count).is_null() && count == 0);
        exact_revision_release(revision);
    }
}
