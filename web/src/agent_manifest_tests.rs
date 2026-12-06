use std::fs;
use std::path::PathBuf;

use crate::{agent_manifest::SIDECAR_PATH, build, build_with_agent_manifest, Build};

fn temp_dir(label: &str) -> PathBuf {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "exact-web-agent-manifest-{label}-{}-{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    dir
}

fn write_app(app_dir: &std::path::Path, contract_src: &str, app_json: &str) {
    fs::create_dir_all(app_dir).unwrap();
    fs::write(app_dir.join("app.contract"), contract_src).unwrap();
    fs::write(app_dir.join("app.json"), app_json).unwrap();
}

#[test]
fn seeded_agent_manifest_sidecar_is_opt_in_and_zero_js() {
    let app_dir = temp_dir("app");
    let out_default = temp_dir("out-default");
    let out_manifest = temp_dir("out-manifest");
    let src = r#"routes nav
  home "/" render=build
  about "/about" render=build
  notfound render=build

component App
  view
    main
      if top(nav).name == "home"
        text "Welcome"
      if top(nav).name == "about"
        text "About"
      if top(nav).name == "notfound"
        text "Not found"
"#;
    write_app(
        &app_dir,
        src,
        r#"{"name":"Site","app":{"id":"com.example.site","name":"Site"}}"#,
    );

    let env_default = build(&Build {
        app: app_dir.clone(),
        out: out_default.clone(),
        development: false,
        fragment: None,
    });
    assert_eq!(
        env_default.verdict,
        exact_op::Verdict::Pass,
        "{env_default:?}"
    );
    assert!(!out_default.join(SIDECAR_PATH).exists());

    let env_manifest = build_with_agent_manifest(&Build {
        app: app_dir.clone(),
        out: out_manifest.clone(),
        development: false,
        fragment: None,
    });
    assert_eq!(
        env_manifest.verdict,
        exact_op::Verdict::Pass,
        "{env_manifest:?}"
    );
    let sidecar_path = out_manifest.join(SIDECAR_PATH);
    assert!(sidecar_path.exists());

    // HTML documents are byte-identical (0 B runtime HTML/CSS/JS overhead).
    assert_eq!(
        fs::read(out_default.join("index.html")).unwrap(),
        fs::read(out_manifest.join("index.html")).unwrap()
    );
    assert_eq!(
        fs::read(out_default.join("about/index.html")).unwrap(),
        fs::read(out_manifest.join("about/index.html")).unwrap()
    );

    // Sidecar parses as a valid AgentManifest JSON carrying routes and 64-hex digest.
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(&sidecar_path).unwrap()).unwrap();
    assert_eq!(manifest["schema_version"], 1);
    assert_eq!(manifest["routes"].as_array().unwrap().len(), 2);
    assert_eq!(manifest["routes"][0]["pattern"], "/");
    assert_eq!(manifest["routes"][1]["pattern"], "/about");
    assert_eq!(manifest["manifest_digest"].as_str().unwrap().len(), 64);

    // Seed: colliding route `/.well-known/exact-agent.json` is refused rather than overwritten.
    let collide_dir = temp_dir("collide-app");
    let collide_out = temp_dir("collide-out");
    let collide_src = r#"routes nav
  home "/" render=build
  collide "/.well-known/exact-agent.json" render=build
  notfound render=build

component App
  view
    main
      if top(nav).name == "home"
        text "Home"
      if top(nav).name == "collide"
        text "Collision"
      if top(nav).name == "notfound"
        text "Not found"
"#;
    write_app(
        &collide_dir,
        collide_src,
        r#"{"name":"Collide","app":{"id":"com.example.collide","name":"Collide"}}"#,
    );
    let env_collide = build_with_agent_manifest(&Build {
        app: collide_dir.clone(),
        out: collide_out.clone(),
        development: false,
        fragment: None,
    });
    assert_eq!(
        env_collide.verdict,
        exact_op::Verdict::Findings,
        "{env_collide:?}"
    );
    assert!(!collide_out.exists());

    let _ = fs::remove_dir_all(&app_dir);
    let _ = fs::remove_dir_all(&out_default);
    let _ = fs::remove_dir_all(&out_manifest);
    let _ = fs::remove_dir_all(&collide_dir);
    let _ = fs::remove_dir_all(&collide_out);
}
