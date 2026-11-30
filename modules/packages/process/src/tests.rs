use super::*;

#[test]
fn safe_minimal_env_pty_resize_and_destroy_reap_work() {
    schema().validate().unwrap();
    let mut host_env = BTreeMap::new();
    host_env.insert("PATH".into(), "/usr/bin:/bin".into());
    host_env.insert("AWS_SECRET_ACCESS_KEY".into(), "super-secret".into());

    let mut sess = ProcessSession::default();
    let cid = sess
        .spawn(
            SpawnSpec {
                program: "git".into(),
                args: vec!["status".into()],
                pty: Some(PtySize { cols: 80, rows: 24 }),
                sandbox: SandboxProfile::SeatbeltReadOnly,
                requested_host_env: vec![],
                explicit_env: BTreeMap::new(),
            },
            &host_env,
            &BTreeSet::new(),
        )
        .unwrap();
    let child_env = sess.child_env(cid).unwrap();
    assert!(child_env.contains_key("PATH"));
    assert!(!child_env.contains_key("AWS_SECRET_ACCESS_KEY"));

    sess.resize_pty(
        cid,
        PtySize {
            cols: 120,
            rows: 40,
        },
    )
    .unwrap();
    sess.destroy();
    assert_eq!(sess.reaped_on_destroy(), &[cid]);
}

#[test]
fn seeded_refuses_ungranted_host_env_leak_and_zero_pty_dimensions() {
    let mut host_env = BTreeMap::new();
    host_env.insert("API_TOKEN".into(), "secret".into());
    let mut sess = ProcessSession::default();
    assert_eq!(
        sess.spawn(
            SpawnSpec {
                program: "env".into(),
                args: vec![],
                pty: None,
                sandbox: SandboxProfile::None,
                requested_host_env: vec!["API_TOKEN".into()],
                explicit_env: BTreeMap::new(),
            },
            &host_env,
            &BTreeSet::new(),
        ),
        Err(ProcessError::EnvReadGrantDenied("API_TOKEN".into()))
    );
    assert!(matches!(
        validate_pty_size(PtySize { cols: 0, rows: 24 }),
        Err(ProcessError::InvalidPtySize(_))
    ));
}
