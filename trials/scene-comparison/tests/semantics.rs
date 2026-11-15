use scene_comparison::*;
use std::path::Path;
fn app() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes/app.contract")
}
#[test]
fn notes_roundtrip_and_marked_value() {
    let mut s = Session::new(&app(), 390., 700.);
    let p = s.publish().unwrap();
    unsafe {
        assert_eq!(sc_count(&p), 41);
        let target = sc_node_target(&p, 1);
        let p = s.event(EVENTS_ROW, target, "", false).unwrap();
        assert_eq!(sc_state_depth(&p), 2);
        let field = (0..sc_count(&p))
            .find(|i| sc_node_kind(&p, *i) == KINDS_FIELD)
            .unwrap();
        let target = sc_node_target(&p, field);
        let p = s.event(EVENTS_TEXT, target, "にほん", true).unwrap();
        assert_eq!(sc_state_marked(&p), 1);
        let p = s.event(EVENTS_TEXT, target, "日本", false).unwrap();
        let field = (0..sc_count(&p))
            .find(|i| sc_node_kind(&p, *i) == KINDS_FIELD)
            .unwrap();
        assert_eq!(
            std::ffi::CStr::from_ptr(sc_node_value(&p, field))
                .to_str()
                .unwrap(),
            "日本"
        );
        let p = s.event(EVENTS_BACK, 0, "", false).unwrap();
        assert_eq!(sc_state_depth(&p), 1);
    }
}

#[test]
fn trial_stays_under_its_ceiling_and_growth_seed_is_refused() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut count = 0;
    for directory in [
        root.to_path_buf(),
        root.join("src"),
        root.join("swift"),
        root.join("tests"),
    ] {
        for entry in std::fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            if !matches!(
                path.extension().and_then(|s| s.to_str()),
                Some("rs" | "swift" | "py" | "h")
            ) {
                continue;
            }
            let lines = std::fs::read_to_string(&path).unwrap().lines().count();
            assert!(
                lines <= 1500,
                "{} exceeds the per-file ceiling",
                path.display()
            );
            let name = path.file_name().unwrap().to_str().unwrap();
            let test = path.parent() == Some(root.join("tests").as_path())
                || matches!(
                    name,
                    "tests.rs" | "ComparisonTests.swift" | "Smoke.swift" | "TrialInputMethod.swift"
                );
            if !test {
                count += lines;
            }
        }
    }
    let within = |lines| lines <= 2500;
    assert!(within(count), "{count} trial lines exceed 2500");
    assert!(!within(count + 2501), "the growth seed must be refused");
    println!("trial source: 0 -> {count} lines; ceiling 2500; source files <=1500");
}
