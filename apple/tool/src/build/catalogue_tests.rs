use super::*;

#[test]
fn catalogue_stamp_refuses_an_incomplete_or_different_publication() {
    let name = format!("catalogue-stamp-test-{}", std::process::id());
    let directory = root().join("target").join(name);
    fs::create_dir_all(&directory).unwrap();
    let _cleanup = prebuilt::Building(directory.clone());
    for simulator in [true, false] {
        let platform = names(simulator).0;
        let missing = verify(&directory, simulator, "inputs-a")
            .unwrap_err()
            .to_string();
        assert!(missing.contains(&format!("{platform} catalogue")) && missing.contains("inputs-a"));
        let stamp = directory.join("stamp");
        fs::write(&stamp, "inputs-a").unwrap();
        verify(&directory, simulator, "inputs-a").unwrap();
        let stale = verify(&directory, simulator, "inputs-b")
            .unwrap_err()
            .to_string();
        assert!(stale.contains(&format!("prebuild {platform}")) && stale.contains("inputs-b"));
        fs::remove_file(stamp).unwrap();
    }
}

#[test]
fn the_tier_admits_a_declared_reader_and_the_catalogue_s_own_publisher() {
    let device = names(false).2;
    assert!(reads(None, false, device));
    assert!(reads(Some(""), true, device));
    assert!(reads(Some(device), false, device));
    assert!(!reads(Some(""), false, device));
    assert!(!reads(Some(names(true).2), false, device));
}
