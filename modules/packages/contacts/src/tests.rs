use super::*;

#[test]
fn contact_writes_valid_uris_and_observer_destroy_work() {
    schema().validate().unwrap();
    validate_android_contact_uri("content://com.android.contacts/contacts/42").unwrap();
    let mut c = ContactsSession::default();
    c.start_observing().unwrap();
    c.upsert_contact(ContactRecord {
        id: "c1".into(),
        display_name: "Transit Desk".into(),
        phones: vec!["+15550199".into()],
    })
    .unwrap();
    assert_eq!(c.count(), 1);
    c.destroy();
    assert!(!c.observers_active());
}

#[test]
fn seeded_refuses_unsafe_contact_uri_and_empty_name() {
    assert!(matches!(
        validate_android_contact_uri("content://settings/secure/1"),
        Err(ContactsError::UnsafeContactUri(_))
    ));
    let mut c = ContactsSession::default();
    assert_eq!(
        c.upsert_contact(ContactRecord {
            id: "c2".into(),
            display_name: "  ".into(),
            phones: vec![],
        }),
        Err(ContactsError::EmptyDisplayName)
    );
}
