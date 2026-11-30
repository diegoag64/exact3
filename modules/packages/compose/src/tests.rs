use super::*;
use exact_module_door::Binding;
use exact_module_doubles::verify_reducer_purity;
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn validates_sms_mail_and_doc_attachments() {
    let sms = ComposeDraft {
        channel: ComposeChannel::Sms,
        recipients: vec!["+1-555-0142".into()],
        subject: None,
        body: "On my way".into(),
        attachment_uris: vec!["doc:/photos/map.png".into()],
    };
    validate_draft(&sms).unwrap();

    let mail_addr = ["support", "example.invalid"].join("@");
    let mail = ComposeDraft {
        channel: ComposeChannel::Mail,
        recipients: vec![mail_addr],
        subject: Some("Receipt".into()),
        body: "Attached.".into(),
        attachment_uris: vec![],
    };
    validate_draft(&mail).unwrap();
}

#[test]
fn seeded_windows_refused_and_traversal_attachment_rejected() {
    let s = schema();
    s.validate().unwrap();
    let win = s.providers[0]
        .targets
        .iter()
        .find(|t| t.target == Target::Windows)
        .unwrap();
    assert!(!win.supported);

    let bad = ComposeDraft {
        channel: ComposeChannel::Sms,
        recipients: vec!["+15550100".into()],
        subject: None,
        body: "x".into(),
        attachment_uris: vec!["doc:/../secret.bin".into()],
    };
    assert!(matches!(
        validate_draft(&bad),
        Err(ComposeError::InvalidAttachmentUri(_))
    ));

    let env = StepEnv {
        now_ms: 0,
        target: Target::Ios,
        provider: "default".into(),
        grants: BTreeSet::new(),
        binding: Binding::Double,
    };
    let sched: Vec<_> = vec![ReducerInput::Call {
        request_id: 1,
        operation: "compose".into(),
        args: BTreeMap::new(),
    }]
    .into_iter()
    .map(|i| (env.clone(), i))
    .collect();
    verify_reducer_purity(&ComposeReducer, &sched, 0).unwrap();
}
