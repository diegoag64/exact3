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
fn native_controls_admit_publication() {
    for node in [
        "select value=draft input=edit aria-label=\"Choice\"\n      option \"A\" value=\"a\"\n      option \"B\" value=\"b\"",
        "input type=\"checkbox\" checked=checked input=keep aria-label=\"Check\"",
    ] {
        let source = format!("component App\n  state draft = \"a\"\n  state checked = false\n  action edit(value: string)\n    draft = \"a\"\n  action keep(value: bool)\n    checked = false\n  view\n    {node}\n");
        let temp = tempfile::tempdir().unwrap();
        std::fs::write(temp.path().join("app.json"), include_str!("../../apps/hello/app.json")).unwrap();
        std::fs::write(temp.path().join("app.contract"), source).unwrap();
        let result = exact_static_web::build(&exact_static_web::Build {app:temp.path().into(),out:temp.path().join("site"),development:true,fragment:None});
        println!("CONTROL_ADMISSION={node}: {:?}", result.findings.iter().map(|d| &d.message).collect::<Vec<_>>());
        assert_eq!(result.exit_code, 0, "{:?}", result.findings);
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
    covered_publications("covered", include_str!("fixtures/turn-covered.contract"));
}

#[test]
fn covered_conditional_owner_fixture_publishes() {
    let source = include_str!("fixtures/turn-covered.contract");
    let from = "for id in (shown ? [0,1] : [1]) key=id\n                Editor(id=id)";
    assert_eq!(source.matches(from).count(), 1);
    covered_publications("covered-arm", &source.replace(from, "for id in [0,1] key=id\n                if id != 0 or shown\n                  Editor(id=id)"));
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
    covered_publications("covered-nested", &source.replace(from, "              column\n                for id in (shown ? [0,1] : [1]) key=id\n                  Editor(id=id)"));
}

fn covered_publications(name: &str, source: &str) {
    publish(name, source, true);
    publish(&format!("{name}-release"), source, false);
}

#[test]
fn covered_members_fixture_publishes() {
    let source = include_str!("fixtures/covered-members.contract");
    let viewport = window_members(&stack_members(source));
    let scroller = replace_fixture(
        source,
        "column testId=\"rows\"",
        "column height=240 overflow-y=\"auto\" testId=\"rows\"",
    );
    let equal = replace_fixture(
        source,
        "for row in members key=",
        "for row in rows.slice(0, 1) key=",
    );
    let equal = replace_fixture(
        &equal,
        "      text `${rows.length}` testId=\"loaded\"",
        "      text `${rows.length}` testId=\"loaded\"\n      text (pending(rows) ? \"pending\" : \"ready\") testId=\"status\"",
    );
    let equal = replace_fixture(
        &equal,
        "              text `${count}`",
        "              text `${count}`\n              text (pending(rows) ? \"pending\" : \"ready\")",
    );
    let editor = |source: &str, at: &str| {
        let rows =
            format!("{at}button press=pressRow testId=`row-${{row}}`\n{at}  text `Row ${{row}}`");
        let source = replace_fixture(
            source,
            &rows,
            &format!(
                "{at}column\n{at}  button press=pressRow testId=`row-${{row}}`\n{at}    text `Row ${{row}}`\n{at}  Editor(id=row)"
            ),
        );
        format!(
            "{source}\ncomponent Editor\n  props\n    id: number\n  state draft = \"\"\n  action edit(value: string)\n    draft = value\n  view\n    input value=draft input=edit testId=`draft-${{id}}` aria-label=\"Draft\"\n"
        )
    };
    let resource_editor = editor(source, "                    ");
    let window_editor = editor(&viewport, "                  ");
    for development in [false, true] {
        let mode = if development { "dev" } else { "release" };
        publish(&format!("members-{mode}"), source, development);
        publish(&format!("member-window-{mode}"), &viewport, development);
        publish(&format!("member-scroller-{mode}"), &scroller, development);
        publish(&format!("member-equal-{mode}"), &equal, development);
        publish(
            &format!("member-retire-window-{mode}"),
            &window_editor,
            development,
        );
        publish(
            &format!("member-retire-resource-{mode}"),
            &resource_editor,
            development,
        );
        for gates in [1, 16] {
            let source = gated_members(gates);
            publish(
                &format!("member-gates-{gates}-{mode}"),
                &source,
                development,
            );
        }
    }
}

fn stack_members(source: &str) -> String {
    let stack = replace_fixture(
        source,
        "  tab home \"/\"\n  tab search \"/search\"",
        "  home \"/\" render=build\n    search \"/search\" render=build",
    );
    let stack = replace_fixture(
        &stack,
        "    nav = select(nav, name)",
        "    nav = name == \"home\" ? back(nav) : push(nav, \"/search\")",
    );
    let tabs =
        "      for tab in nav.tabs key=tab.name\n        for visit in tab.stack key=visit.id\n";
    assert_eq!(stack.matches(tabs).count(), 1);
    let (root, visits) = stack.split_once(tabs).unwrap();
    let visits = visits
        .lines()
        .map(|line| &line[2..])
        .collect::<Vec<_>>()
        .join("\n");
    format!("{root}      for visit in stack(nav) key=visit.id\n{visits}\n")
}

fn window_members(source: &str) -> String {
    let viewport = replace_fixture(
        source,
        "component App\n",
        "shape Window\n  height: number\n\ncomponent App\n  resource window = exactViewport() as shape Window\n",
    );
    let viewport = replace_fixture(
        &viewport,
        "for row in members key=",
        "for row in members.slice(0, window.height >= 600 ? 8 : 1) key=",
    );
    replace_fixture(
        &viewport,
        "      text `${rows.length}` testId=\"loaded\"",
        "      text `${rows.length}` testId=\"loaded\"\n      text (window.height >= 600 ? \"tall\" : \"short\") testId=\"height\"",
    )
}

fn gated_members(gates: usize) -> String {
    let mut source = include_str!("fixtures/covered-gates.contract").to_owned();
    for i in 0..gates {
        source = replace_fixture(
            &source,
            "  state count = 0",
            &format!("  state gate{i} = true\n  state count = 0"),
        );
        source.push_str(&format!(
            "                if gate{i}\n                  for id in [0] key=id\n                    button press=increment testId=`row-${{id + {i}}}`\n                      text `${{id}}`\n"
        ));
    }
    source
}

fn replace_fixture(source: &str, from: &str, to: &str) -> String {
    assert_eq!(source.matches(from).count(), 1, "{from}");
    source.replace(from, to)
}
