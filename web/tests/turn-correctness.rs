use std::path::Path;

fn publish(name: &str, source: &str, development: bool) {
    let temp = tempfile::tempdir().unwrap();
    std::fs::write(
        temp.path().join("app.json"),
        include_str!("../../apps/hello/app.json"),
    )
    .unwrap();
    std::fs::write(temp.path().join("app.contract"), source).unwrap();
    let out = temp.path().join("site");
    let result = exact_static_web::build(&exact_static_web::Build {
        app: temp.path().into(),
        out: out.clone(),
        development,
        fragment: None,
    });
    assert_eq!(result.exit_code, 0, "{name}: {:?}", result.findings);
    if let Some(dest) = std::env::var_os("EXACT_TURN_CASES") {
        std::fs::create_dir_all(&dest).unwrap();
        std::fs::copy(
            out.join("index.html"),
            Path::new(&dest).join(format!("{name}.html")),
        )
        .unwrap();
    }
}

#[test]
fn controlled_event_paths_publish() {
    publish(
        "controls",
        include_str!("fixtures/turn-controls.contract"),
        true,
    );
}

#[test]
fn unadmitted_controls_refuse_publication() {
    for node in [
        "select value=draft input=edit aria-label=\"Choice\"\n      option \"A\" value=\"a\"\n      option \"B\" value=\"b\"",
        "textarea value=draft input=edit aria-label=\"Draft\"",
        "input type=\"checkbox\" checked=checked input=keep aria-label=\"Check\"",
    ] {
        let source = format!("component App\n  state draft = \"a\"\n  state checked = false\n  action edit(value: string)\n    draft = \"a\"\n  action keep(value: bool)\n    checked = false\n  view\n    {node}\n");
        let temp = tempfile::tempdir().unwrap();
        std::fs::write(temp.path().join("app.json"), include_str!("../../apps/hello/app.json")).unwrap();
        std::fs::write(temp.path().join("app.contract"), source).unwrap();
        let result = exact_static_web::build(&exact_static_web::Build {app:temp.path().into(),out:temp.path().join("site"),development:true,fragment:None});
        println!("CONTROL_ADMISSION={node}: {:?}", result.findings.iter().map(|d| &d.message).collect::<Vec<_>>());
        assert_ne!(result.exit_code, 0);
    }
}

#[test]
fn stateless_instance_cache_fixture_publishes() {
    publish(
        "lifetime",
        include_str!("fixtures/turn-lifetime.contract"),
        true,
    );
}

#[test]
fn enclosed_navigation_fixture_publishes() {
    publish(
        "enclosed",
        include_str!("../../apps/web-fixture/navigation-shell/app.contract"),
        true,
    );
}

#[test]
fn refused_preparation_fixture_publishes() {
    publish(
        "refusal",
        include_str!("fixtures/turn-refusal.contract"),
        true,
    );
}

#[test]
fn covered_owner_fixture_publishes() {
    publish(
        "covered",
        include_str!("fixtures/turn-covered.contract"),
        true,
    );
}

#[test]
fn covered_conditional_owner_fixture_publishes() {
    let source = include_str!("fixtures/turn-covered.contract");
    let from = "for id in (shown ? [0,1] : [1]) key=id\n                Editor(id=id)";
    assert_eq!(source.matches(from).count(), 1);
    publish("covered-arm", &source.replace(from, "for id in [0,1] key=id\n                if id != 0 or shown\n                  Editor(id=id)"), true);
}

#[test]
fn release_literal_fixture_publishes() {
    publish(
        "release-literal",
        include_str!("fixtures/turn-release.contract"),
        false,
    );
}

#[test]
fn numeric_derive_style_fixture_publishes() {
    let source = include_str!("root-styles.contract");
    let from = "width=(step == 0 ? 20 : 40)";
    assert_eq!(source.matches(from).count(), 1);
    let source = source.replace(from, "width=size");
    let from = "  derive ink";
    assert_eq!(source.matches(from).count(), 1);
    let source = source.replace(from, "  derive size = step == 0 ? 20 : 40\n  derive ink");
    publish("numeric-style", &source, false);
}

#[test]
fn nested_focus_commit_fixture_publishes() {
    publish("focus", include_str!("fixtures/turn-focus.contract"), true);
}

#[test]
fn signed_zero_cache_fixture_publishes() {
    publish("zero", include_str!("fixtures/turn-zero.contract"), true);
}

#[test]
fn signed_zero_slot_fixture_publishes() {
    publish(
        "zero-slot",
        include_str!("fixtures/turn-zero-slot.contract"),
        true,
    );
}

#[test]
fn covered_nested_owner_fixture_publishes() {
    let source = include_str!("fixtures/turn-covered.contract");
    let from =
        "              for id in (shown ? [0,1] : [1]) key=id\n                Editor(id=id)";
    assert_eq!(source.matches(from).count(), 1);
    publish("covered-nested", &source.replace(from, "              column\n                for id in (shown ? [0,1] : [1]) key=id\n                  Editor(id=id)"), true);
}
