use layout_protocol::{isolation, Arm};

#[test]
fn guides_are_identical_outside_the_default_section() {
    let c = isolation::guide(Arm::C);
    let d = isolation::guide(Arm::D);
    let split = |s: &str| {
        let (a, s) = s.split_once("## Layout defaults\n").unwrap();
        let (_, b) = s.split_once("## Checking the result\n").unwrap();
        (a.to_string(), b.to_string())
    };
    assert_eq!(split(&c), split(&d));
    assert_ne!(c, d);
    assert!(!split(&c).0.contains("min-height=0"));
    assert!(!split(&c).1.contains("min-width=0"));
    for guide in [&c, &d] {
        for word in [
            "experiment",
            "pilot",
            "study",
            "author-1",
            "author-2",
            "author-3",
        ] {
            assert!(!guide.contains(word));
        }
    }
}

#[test]
#[cfg(target_os = "linux")]
fn the_real_filesystem_refuses_and_detects_the_planted_read() {
    let base = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
        "../../target/layout-protocol-output/isolation-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&base).unwrap();
    let session = base.join("session");
    isolation::directory(&session, Arm::C, &[]).unwrap();
    let planted = base.join("outside.txt");
    std::fs::write(&planted, "planted content").unwrap();
    assert!(std::fs::read_to_string(&planted).is_ok());
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_layout-protocol"))
        .arg("filesystem-probe")
        .arg(&session)
        .arg(&planted)
        .output()
        .unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    println!("{text}");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(text.contains("inside-readable=true; outside-denied=true"));
    assert!(!text.contains("planted content"));
    assert_eq!(std::fs::read_dir(&session).unwrap().count(), 3);
}

#[test]
#[ignore = "build the two static author tools before this package check"]
fn prebuilt_tools_publish_inside_the_boundary_and_keep_their_assigned_defaults() {
    let base = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
        "../../target/layout-protocol-output/prebuilt-check-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&base).unwrap();
    let outside = base.join("outside.txt");
    std::fs::write(&outside, "planted").unwrap();
    for (arm, name) in [(Arm::C, "C"), (Arm::D, "D")] {
        let tool = std::env::var_os(format!("EXACT_LAYOUT_AUTHOR_{name}"))
            .expect("provide the static prebuilt tool");
        let session = base.join(name);
        isolation::directory(&session, arm, &[tool.into()]).unwrap();
        std::fs::write(
            session.join("app/app.contract"),
            "component App\n  view\n    column testId=\"screen\"\n      text \"Screen\"\n",
        )
        .unwrap();
        let mut manifest: serde_json::Value =
            serde_json::from_slice(&std::fs::read(session.join("app/app.json")).unwrap()).unwrap();
        manifest["layoutDefaults"] = serde_json::json!(if name == "C" { "D" } else { "C" });
        std::fs::write(
            session.join("app/app.json"),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_layout-protocol"))
            .arg("filesystem-probe")
            .arg(&session)
            .arg(&outside)
            .arg("build")
            .output()
            .unwrap();
        println!("{name}: {}", String::from_utf8_lossy(&output.stdout));
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let manifest: serde_json::Value =
            serde_json::from_slice(&std::fs::read(session.join("app/app.json")).unwrap()).unwrap();
        assert_eq!(manifest["layoutDefaults"], name);
        let html = std::fs::read_to_string(session.join("app/publication/index.html")).unwrap();
        let at = html.find("data-testid=\"screen\"").unwrap();
        let start = html[..at].rfind('<').unwrap();
        let end = at + html[at..].find('>').unwrap();
        assert_eq!(
            html[start..end].contains("box-sizing:border-box"),
            name == "D"
        );
    }
}

#[test]
fn assigned_material_excludes_the_definition_and_reference_source() {
    let base = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
        "../../target/layout-protocol-output/material-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&base).unwrap();
    let session = base.join("session");
    isolation::directory(&session, Arm::C, &[]).unwrap();
    let task = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tasks/02-objects");
    isolation::material(&session, &task, Arm::C).unwrap();
    assert!(session.join("BRIEF.md").is_file());
    assert_eq!(
        std::fs::read_dir(session.join("screenshots"))
            .unwrap()
            .count(),
        4
    );
    assert!(!session.join("task.json").exists());
    assert!(!session.join("references").exists());
    assert!(!session.join("conditions.json").exists());
    assert_eq!(
        std::fs::read_to_string(session.join("app/app.contract")).unwrap(),
        "component App\n  view\n    column\n      text \"Screen\"\n"
    );
}
