use super::*;
#[test]
fn installed_lookup_refuses_missing_and_unpinned_helpers() {
    let tmp = tempfile::tempdir().unwrap();
    let core = tmp.path().join("core");
    let checkout = tmp.path().join("checkout");
    std::fs::create_dir_all(core.join("bin")).unwrap();
    std::fs::create_dir_all(&checkout).unwrap();
    std::fs::write(checkout.join("helper.mjs"), "checkout").unwrap();
    let expected = tmp
        .path()
        .join("a".repeat(64))
        .join("session/web/helper.mjs");
    std::fs::create_dir_all(expected.parent().unwrap()).unwrap();
    std::fs::write(&expected, "installed").unwrap();
    std::fs::write(
        core.join("manifest.json"),
        serde_json::json!({"parts":{"browser":{"sha256":"a".repeat(64)}}}).to_string(),
    )
    .unwrap();
    assert_eq!(
        helper_at(&core.join("bin/exact"), &checkout).unwrap(),
        expected
    );
    std::fs::remove_file(&expected).unwrap();
    assert!(helper_at(&core.join("bin/exact"), &checkout).is_err());
    for parts in [
        serde_json::json!({}),
        serde_json::json!({"browser":{"sha256":"../checkout"}}),
    ] {
        std::fs::write(
            core.join("manifest.json"),
            serde_json::json!({"parts":parts}).to_string(),
        )
        .unwrap();
        assert!(helper_at(&core.join("bin/exact"), &checkout).is_err());
    }
}
#[test]
fn contributor_lookup_uses_the_real_checkout_helper() {
    let path = helper_at(
        &std::env::current_exe().unwrap(),
        Path::new(env!("CARGO_MANIFEST_DIR")),
    )
    .unwrap();
    assert!(path.is_file());
}
