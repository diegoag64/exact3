#[path = "fixture.rs"]
mod fixture;

use crate::Writer;
use exact_sync_api::Availability;
use fixture::{native, partition, root};

#[test]
fn grant_reopen_replaces_its_identifier() {
    let root = root();
    let mut writer =
        Writer::<_, ()>::launch(native(), &root.path().join("notes"), partition(1)).unwrap();
    let mut seen = vec![writer.grant.lease().id];
    for _ in 0..2 {
        writer.grant.lease().engine = None;
        assert!(writer.recover().is_none());
        assert_eq!(writer.availability(), Availability::Ready);
        let id = writer.grant.lease().id;
        assert!(
            !seen.contains(&id),
            "a reopened grant must have a new identifier"
        );
        seen.push(id);
    }
    println!("grant identifiers {seen:?}");
}
