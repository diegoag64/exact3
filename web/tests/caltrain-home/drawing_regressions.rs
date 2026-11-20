use super::{stage_drawer, Path, Value, ROOT};
use std::fs;

#[test]
#[ignore = "stages drawing regression publications for Chromium"]
fn drawing_regression_publications() {
    let Ok(output) = std::env::var("EXACT_CALTRAIN_SITE") else {
        panic!("Set EXACT_CALTRAIN_SITE to the regression publication directory");
    };
    let output = Path::new(&output);
    let app = output.join("drawing-regression-app");
    fs::create_dir_all(&app).unwrap();
    let fixture = Path::new(ROOT).join("tests/caltrain-home");
    let mut manifest: Value =
        serde_json::from_slice(&fs::read(fixture.join("app.json")).unwrap()).unwrap();
    for key in ["icons", "rust"] {
        manifest.as_object_mut().unwrap().remove(key);
    }
    fs::write(app.join("app.json"), serde_json::to_vec(&manifest).unwrap()).unwrap();
    stage_drawer(
        &app,
        &fixture,
        &[
            ("spin-trial", "regression-spin.wasm"),
            ("stale-output-trial", "stale-output.wasm"),
            ("trap-trial", "regression-trap.wasm"),
        ],
    );
    for size in [1, 8, 64] {
        let mut source = include_str!("drawing-regressions.contract").to_owned();
        for index in 1..size {
            let elapsed = if index == 1 { "extraElapsed" } else { "0" };
            source.push_str(&format!(
                "      canvas surface=line.map(\"a\", board, {elapsed}, 16) width=\"100%\" height=160 testId=\"map-{index}\"\n        text \"Station\"\n"
            ));
        }
        fs::write(app.join("app.contract"), source).unwrap();
        for (mode, development) in [("release", false), ("development", true)] {
            let result = exact_static_web::build(&exact_static_web::Build {
                app: app.clone(),
                out: output.join(format!("drawing-regression-{mode}-{size}")),
                development,
                fragment: None,
            });
            assert_eq!(result.exit_code, 0, "{mode}/{size}: {:?}", result.findings);
        }
    }
    let source = include_str!("drawing-regressions.contract").replace(
        "  train: number\n  service: string\n  headsign: string\n  at: number",
        "  at: number\n  service: string\n  headsign: string\n  train: number",
    );
    fs::write(app.join("app.contract"), source).unwrap();
    let result = exact_static_web::build(&exact_static_web::Build {
        app: app.clone(),
        out: output.join("drawing-regression-release-order"),
        development: false,
        fragment: None,
    });
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);

    let source = include_str!("drawing-regressions.contract")
        .replace(
            "component App\n",
            "shape Window\n  width: number\n\ncomponent App\n  resource viewport = exactViewport() as shape Window\n",
        )
        .replace("text unrelated.toString()", "text (viewport.width + unrelated).toString()");
    fs::write(app.join("app.contract"), source).unwrap();
    for (mode, development) in [("release", false), ("development", true)] {
        let result = exact_static_web::build(&exact_static_web::Build {
            app: app.clone(),
            out: output.join(format!("drawing-regression-{mode}-refusal")),
            development,
            fragment: None,
        });
        assert_eq!(result.exit_code, 0, "{mode}/refusal: {:?}", result.findings);
    }
}

#[test]
fn publication_requires_the_declared_fixed_memory() {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("app");
    fs::create_dir_all(app.join("drawers")).unwrap();
    fs::write(
        app.join("app.contract"),
        include_str!("drawing-regressions.contract"),
    )
    .unwrap();
    let mut manifest: Value = serde_json::from_str(include_str!("app.json")).unwrap();
    for key in ["icons", "rust"] {
        manifest.as_object_mut().unwrap().remove(key);
    }
    let mut findings = Vec::new();
    for (name, details, declared, rejected) in [
        ("fixed", &[1, 1, 18, 18][..], 18, false),
        ("growable", &[1, 1, 18, 19][..], 18, true),
        ("unlimited", &[1, 0, 18][..], 18, true),
        ("wrong-size", &[1, 1, 18, 18][..], 17, true),
    ] {
        // The payload is a standard core module with a single memory section.
        let mut bytes = b"\0asm\x01\0\0\0".to_vec();
        bytes.extend([5, details.len() as u8]);
        bytes.extend_from_slice(details);
        fs::write(app.join("drawers/map.wasm"), bytes).unwrap();
        manifest["web_drawers"]["map"]["memory_pages"] = Value::from(declared);
        fs::write(app.join("app.json"), serde_json::to_vec(&manifest).unwrap()).unwrap();
        let result = exact_static_web::build(&exact_static_web::Build {
            app: app.clone(),
            out: temp.path().join(name),
            development: false,
            fragment: None,
        });
        if rejected {
            if !result
                .findings
                .iter()
                .any(|diagnostic| diagnostic.message.contains("fixed memory"))
            {
                findings.push(format!(
                    "{name} accepted or refused for another reason: {:?}",
                    result.findings
                ));
            }
        } else if result.exit_code != 0 {
            findings.push(format!("{name} refused: {:?}", result.findings));
        }
    }
    assert!(findings.is_empty(), "{}", findings.join("\n"));
}

#[test]
fn drawing_route_keeps_plain_documents_byte_identical() {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("app");
    fs::create_dir_all(app.join("drawers")).unwrap();
    fs::write(
        app.join("drawers/map.wasm"),
        b"\0asm\x01\0\0\0\x05\x04\x01\x01\x12\x12",
    )
    .unwrap();
    let source = r#"routes nav
  home "/" render=build
    detail "/detail" render=build
  notfound render=build

component App
  derive current = top(nav)
  action navigateTo(url: string)
    nav = go(nav, url)
  view
    main navigationKey=`${current.id}` navigate=navigateTo
      if current.name == "home"
        SURFACE
          text "Map"
      if current.name == "detail"
        link href=path("home") testId="home-link"
          text "Home"
      if current.name == "notfound"
        text "Missing"
"#;
    let manifest = serde_json::json!({
        "name":"Draw route",
        "app":{"id":"com.exact.draw-route","name":"Draw route","origin":"https://draw-route.example"},
        "web_drawers":{
            "map":{"wasm":"drawers/map.wasm", "memory_pages":18,"args":["n"]}
        }
    });
    fs::write(app.join("app.json"), serde_json::to_vec(&manifest).unwrap()).unwrap();
    for (label, surface) in [
        ("drawing", "canvas surface=(1).map() width=120 height=160"),
        ("control", "view width=120 height=160"),
    ] {
        fs::write(app.join("app.contract"), source.replace("SURFACE", surface)).unwrap();
        let result = exact_static_web::build(&exact_static_web::Build {
            app: app.clone(),
            out: temp.path().join(label),
            development: false,
            fragment: None,
        });
        assert_eq!(result.exit_code, 0, "{label}: {:?}", result.findings);
    }
    let documents = ["detail/index.html", "404.html"];
    let different: Vec<_> = documents
        .into_iter()
        .filter(|document| {
            fs::read(temp.path().join("drawing").join(document)).unwrap()
                != fs::read(temp.path().join("control").join(document)).unwrap()
        })
        .collect();
    assert!(
        different.is_empty(),
        "plain documents differ: {different:?}"
    );
    let contents = fs::read_to_string(temp.path().join("drawing/index.html")).unwrap();
    assert!(contents.contains("/drawers/"));
    println!("{} plain documents are byte-identical", documents.len());
}
