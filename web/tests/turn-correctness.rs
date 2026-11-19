use std::path::Path;

fn publish(name: &str, source: &str, development: bool) -> exact_op::Envelope {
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
    result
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
    let shared = include_str!("fixtures/covered-shared.contract");
    let routed = include_str!("fixtures/covered-routed.contract");
    let routed_counts = replace_fixture(
        routed,
        "  state detailGate = true\n",
        "  state detailGate = true\n  state homeKey = \"\"\n  action homeRekey\n    homeKey = \"changed\"\n",
    );
    let routed_counts = replace_fixture(
        &routed_counts,
        "      button press=gate testId=\"gate\"\n",
        "      button press=homeRekey testId=\"home-rekey\"\n        text \"Change Home keys\"\n      button press=gate testId=\"gate\"\n",
    );
    let routed_counts = replace_fixture(
        &replace_fixture(
            &routed_counts,
            "for label in [\"Browse\", \"Recent\"] key=label",
            "for label in [\"Browse\", \"Recent\"] key=(label + homeKey)",
        ),
        "for label in [\"Saved\"] key=label",
        "for label in [\"Saved\"] key=(label + homeKey)",
    );
    let deep = |source: &str, layers: &[&str]| {
        let lines = source.lines().collect::<Vec<_>>();
        let start = lines
            .iter()
            .position(|line| *line == "              if visit.name == \"collection\"")
            .unwrap();
        let end = start
            + lines[start + 1..]
                .iter()
                .take_while(|line| line.starts_with("                "))
                .count()
            + 1;
        let mut result = lines[..start].join("\n") + "\n";
        for (depth, layer) in layers.iter().enumerate() {
            result.push_str(&format!("{}{layer}\n", " ".repeat(14 + 2 * depth)));
        }
        for line in &lines[start..end] {
            result.push_str(&format!("{}{line}\n", " ".repeat(2 * layers.len())));
        }
        result + &lines[end..].join("\n") + "\n"
    };
    let stack = window_members(&stack_visit_loop(&deep(
        &replace_fixture(
            &replace_fixture(
                routed,
                "  tab home \"/\"\n  tab collection \"/collection\"\n  tab detail \"/detail\"\n  notfound",
                "  home \"/\" render=build\n    collection \"/collection\" render=build\n    detail \"/detail\" render=build\n  notfound render=build",
            ),
            "    nav = select(nav, name)",
            "    nav = name == \"home\" ? back(nav) : name == \"detail\" ? push(nav, \"/detail\") : push(nav, \"/collection\")",
        ),
        &["if shown"],
    )));
    let panels = replace_fixture(
        &replace_fixture(
            routed,
            "component App\n",
            "shape Panel\n  id: number\n  name: string\n\ncomponent App\n  state panels = [Panel(id=1, name=\"home\"), Panel(id=2, name=\"collection\"), Panel(id=3, name=\"detail\")]\n",
        ),
        "      for tab in nav.tabs key=tab.name\n        for visit in tab.stack key=visit.id",
        "      if shown\n        for visit in panels key=visit.id",
    );
    let shared_stack = replace_fixture(
        shared,
        "  tab home \"/\"\n  tab collection \"/collection\"\n  tab detail \"/detail\"",
        "  home \"/\" render=build\n    collection \"/collection\" render=build\n    detail \"/detail\" render=build",
    );
    let shared_stack = replace_fixture(
        &shared_stack,
        "    nav = select(nav, name)",
        "    nav = name == \"detail\" ? push(nav, \"/detail\") : top(nav).name == \"detail\" ? back(nav) : push(nav, \"/collection\")",
    );
    let shared_window = window_members(&stack_visit_loop(&shared_stack));
    let shared_scroller = replace_fixture(
        shared,
        "column testId=\"rows\"",
        "column height=240 overflow-y=\"auto\" testId=\"rows\"",
    );
    let shared_equal = replace_fixture(
        shared,
        "for row in members key=",
        "for row in rows.slice(0, 1) key=",
    );
    let shared_equal = shared_equal.replace(
        "              text draft\n",
        "              text draft\n              text `${pending(rows)}`\n",
    );
    let mut failures = Vec::new();
    let small_selector = member_selector(3);
    let large_selector = member_selector(12);
    for development in [false, true] {
        let mode = if development { "dev" } else { "release" };
        for (name, fixture) in [
            ("deep-tab", deep(routed, &["if shown"])),
            ("deep-stack", stack.clone()),
            (
                "deep-tabs-twice",
                deep(routed, &["for copy in [0] key=copy", "if shown"]),
            ),
            (
                "deep-second-test",
                deep(routed, &["if visit.name == \"collection\"", "if shown"]),
            ),
        ] {
            failures.extend(covered_fallback_publication(
                &format!("member-{name}-{mode}"),
                &fixture,
                development,
            ));
        }
        failures.extend(covered_fallback_publication(
            &format!("member-ordinary-panels-{mode}"),
            &panels,
            development,
        ));
        // Main's Brotli document measurements in release and development.
        for (name, source, release, dev) in [
            ("member-shared", shared, 11274, 18944),
            ("member-shared-window", &shared_window, 13330, 21139),
            ("member-shared-scroller", &shared_scroller, 12271, 19983),
            ("member-shared-equal", &shared_equal, 11248, 18941),
            (
                "member-routed",
                include_str!("fixtures/covered-routed.contract"),
                11380,
                19126,
            ),
            ("member-selector-3", &small_selector, 9805, 16880),
            ("member-selector-12", &large_selector, 10538, 18228),
        ] {
            let site = publish(&format!("{name}-{mode}"), source, development);
            let actual = site.result["files"]
                .as_array()
                .unwrap()
                .iter()
                .find(|file| file["file"] == "index.html")
                .unwrap()["brotli"]
                .as_u64()
                .unwrap();
            let baseline = if development { dev } else { release };
            if actual > baseline + 60 {
                failures.push(format!(
                    "{name}-{mode}: {actual} B Brotli exceeds {baseline} + 60 B"
                ));
            }
        }
        publish(&format!("members-{mode}"), source, development);
        publish(&format!("member-window-{mode}"), &viewport, development);
        publish(&format!("member-scroller-{mode}"), &scroller, development);
        publish(&format!("member-equal-{mode}"), &equal, development);
        publish(
            &format!("member-routed-count-{mode}"),
            &routed_counts,
            development,
        );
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
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn covered_fallback_publication(name: &str, source: &str, development: bool) -> Option<String> {
    let filename = format!("{name}.html");
    let expected = include_str!("fixtures/covered-fallback.sha256")
        .lines()
        .filter_map(|line| line.split_once("  "))
        .find_map(|(digest, file)| (file == filename).then_some(digest))
        .unwrap();
    let site = publish(name, source, development);
    let artifact = site
        .artifacts
        .iter()
        .filter(|file| {
            Path::new(&file.path)
                .file_name()
                .is_some_and(|name| name == "index.html")
        })
        .min_by_key(|file| file.path.len())
        .unwrap();
    (artifact.revision != expected).then(|| {
        format!(
            "{name}: digest {} differs from the ordinary membership publication {expected}",
            artifact.revision
        )
    })
}

fn member_selector(arms: usize) -> String {
    use std::fmt::Write;
    let mut source = String::from("routes nav\n  tab zhome \"/\"\n");
    for arm in 1..arms {
        writeln!(source, "    arm{arm:02} \"/arm{arm:02}\"").unwrap();
    }
    source.push_str(
        r#"  tab away "/away"
  notfound

component App
  state count = 0
  state enabled = true
  action visit(path: string)
    nav = push(nav, path)
  action cover
    nav = select(nav, "away")
  action increment
    count = count + 1
  action toggle
    enabled = not enabled
  view
    main navigationKey=`${top(nav).id}`
      button press=cover testId="away"
        text "Cover"
      button press=increment testId="increment"
        text "Increment"
      button press=toggle testId="toggle"
        text "Toggle"
      text `${count}` testId="count"
"#,
    );
    for arm in 1..arms {
        writeln!(
            source,
            "      button press=visit(\"/arm{arm:02}\") testId=\"go-{arm}\"\n        text \"Open\""
        )
        .unwrap();
    }
    source.push_str("      for tab in nav.tabs key=tab.name\n        for visit in tab.stack key=visit.id\n          column navigationKey=`${visit.id}`\n");
    for name in (1..arms)
        .map(|arm| format!("arm{arm:02}"))
        .chain(["zhome".into()])
    {
        writeln!(
            source,
            r#"            if visit.name == "{name}"
              text `${{count}}`
              if enabled
                for row in [0] key=row
                  text "{name}" testId=`visit-${{visit.id}}`"#
        )
        .unwrap();
    }
    source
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
    stack_visit_loop(&stack)
}

fn stack_visit_loop(source: &str) -> String {
    let tabs =
        "      for tab in nav.tabs key=tab.name\n        for visit in tab.stack key=visit.id\n";
    assert_eq!(source.matches(tabs).count(), 1);
    let (root, views) = source.split_once(tabs).unwrap();
    let end = views
        .lines()
        .take_while(|line| line.starts_with("          "))
        .map(|line| line.len() + 1)
        .sum();
    let (visits, rest) = views.split_at(end);
    let visits = visits
        .lines()
        .map(|line| &line[2..])
        .collect::<Vec<_>>()
        .join("\n");
    format!("{root}      for visit in stack(nav) key=visit.id\n{visits}\n{rest}")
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
