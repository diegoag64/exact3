use super::*;
use crate::{exact_apple_origin_start, OriginRegistry};
use exact_apple_session::identifiers::exact_identifier_cursor_free;
use exact_engine_api::{Measurement, Metrics, Revision, StyledPlatform};
use exact_origin_start::Progress;
use std::{collections::BTreeMap, path::Path, ptr, slice, sync::mpsc, time::Duration};

#[no_mangle]
extern "C" fn exact_apple_origin_product_links() -> *mut c_void {
    let mut links = OriginRegistry::core();
    links.select_lists();
    links.linked.1 = exact_apple_session::accessibility::ACCESSIBLE_RECEIPTS;
    links.into_raw()
}

struct Measure;

impl StyledPlatform for Measure {
    fn measure(&self, _: &Measurement<'_>) -> Metrics {
        Metrics {
            width: 40.,
            height: 22.,
            baseline: 17.,
        }
    }
}

extern "C" fn receive(context: *mut c_void, _: u32, node: u32, bytes: *const u8, count: usize) {
    let names = unsafe { &mut *context.cast::<BTreeMap<String, u32>>() };
    if !bytes.is_null() {
        let bytes = unsafe { slice::from_raw_parts(bytes, count) };
        if let Ok(name) = std::str::from_utf8(bytes) {
            names.insert(name.into(), node);
        }
    }
}

#[test]
fn the_certified_session_reads_identifiers_at_the_viewport_it_opens_with() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notebook/app.contract");
    let app = contract::compile_path_collection_mapped(&source).unwrap();
    let directory = tempfile::tempdir().unwrap();
    let (wake, reports) = mpsc::channel();
    #[cfg(feature = "startup-probe")]
    let probe = std::sync::Arc::new(Probe::default());
    let mut starting = exact_apple_origin_start(
        app.envelope,
        directory.path().join("Origin"),
        1,
        Box::new(Measure),
        Viewport {
            width: 402.,
            height: 750.,
            font: 17.,
        },
        Duration::from_secs(5),
        Box::new(move || {
            let _ = wake.send(());
        }),
        #[cfg(feature = "startup-probe")]
        probe.clone(),
    )
    .unwrap()
    .joining();
    let started = loop {
        match starting.pump() {
            Progress::Waiting(waiting) => starting = waiting,
            Progress::Ready(started) => break started,
            Progress::Refused(refused) => panic!("{refused}"),
        }
        reports.recv_timeout(Duration::from_secs(5)).unwrap();
    };
    let session = Presentation::new(
        started,
        #[cfg(feature = "startup-probe")]
        probe,
    );
    let url = b"exact3:///";
    let mut names = BTreeMap::<String, u32>::new();
    let revision = unsafe {
        assert!(exact_origin_view_resize(session, 322., 750., 17.));
        assert!(exact_origin_view_open(session, url.as_ptr(), url.len()));
        let revision = exact_origin_view_take(session).cast::<Revision>();
        assert!(!revision.is_null(), "open produced the first revision");
        let cursor = exact_origin_view_identifiers(
            session,
            ptr::null_mut(),
            ptr::from_mut(&mut names).cast(),
            receive,
        );
        exact_identifier_cursor_free(cursor);
        exact_origin_view_free(session);
        Box::from_raw(revision)
    };
    assert_eq!(revision.nodes.first().unwrap().width, 322.);
    let id = names
        .get("notes")
        .expect("deliver the authored list identifier");
    assert!(
        revision.nodes.iter().any(|node| node.node == *id),
        "the identifier does not refer to the mounted list"
    );
}
