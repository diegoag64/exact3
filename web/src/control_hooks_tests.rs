use super::*;

#[test]
fn seeded_control_hooks_require_each_anchor_exactly_once() {
    let plan = contract::compile(
        &include_str!("../tests/fixtures/native-checkbox.contract")
            .replace("input=keep", "input=keep change=keep"),
    )
    .unwrap();
    let hooks = Hooks::for_plan(&Plan::new(&plan), false);
    let rows = hooks.rows("dropPins(node);", false);
    assert!(rows
        .remove()
        .contains("controlDrop(node);dropPins(node);node.remove();"));
    for template in ["before", "/*control.visit*//*control.visit*/"] {
        assert!(parts(template, &[("visit", "")]).is_err());
    }
}

/// A page's markup and the control needs its publication receipt lists.
/// The manifest is the test's own.
fn published(state: &str, actions: &str, view: &str) -> (String, Vec<String>) {
    let dir = tempfile::tempdir().unwrap();
    let manifest = serde_json::json!({
        "name": "Control writer",
        "app": {"id": "dev.exact.fixture.control-writer", "name": "Control writer"},
    });
    std::fs::write(dir.path().join("app.json"), manifest.to_string()).unwrap();
    std::fs::write(
        dir.path().join("app.contract"),
        format!("component App\n{state}{actions}  view\n    column\n{view}"),
    )
    .unwrap();
    let result = crate::build(&crate::Build {
        app: dir.path().into(),
        out: dir.path().join("site"),
        development: false,
        fragment: None,
    });
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let needs = result.result["control_needs"]["index.html"]["union"]
        .as_array()
        .map(|parts| {
            parts
                .iter()
                .map(|p| p.as_str().unwrap().to_owned())
                .collect()
        })
        .unwrap_or_default();
    let html = std::fs::read_to_string(dir.path().join("site/index.html")).unwrap();
    (html, needs)
}

/// The control writer is linked by a control that writes and by nothing else
/// (LLP 1172.011.000 §7). Each seed adds the one fact that makes a control
/// write, and the same check then finds the writer.
#[test]
fn seeded_writer_is_linked_only_by_a_control_that_writes() {
    let writer = |html: &str| {
        ["function controlPublish(", "function controlRepair("]
            .map(|name| html.matches(name).count())
    };
    let count = "  state count = 0\n";
    let bump = "  action bump\n    count = count + 1\n";
    let shown = "      text `${count}` testId=\"shown\"\n";
    // A field whose only handler receives no value is the platform's alone.
    let (unread, _) = published(
        count,
        bump,
        &format!("      input blur=bump aria-label=\"Field\"\n{shown}"),
    );
    assert_eq!(writer(&unread), [0, 0], "{unread}");
    // A bound field on a page where no turn runs keeps its markup.
    let draft = "  state draft = \"kept\"\n";
    let (quiet, needs) = published(draft, "", "      input value=draft aria-label=\"Field\"\n");
    assert_eq!(writer(&quiet), [0, 0], "{quiet}");
    assert!(!quiet.contains("<script") && !quiet.contains(" readonly"));
    // Its receipt agrees with its markup on readonly.
    assert!(!needs.iter().any(|p| p == "readonly"), "{needs:?}");
    // A window rebuilds its rows, so an unread bound field in one stays readonly.
    let (windowed, needs) = published(
        draft,
        "",
        "      list virtualized=true estimated-item-height=40 appearance=\"none\" display=\"block\" height=120 overflow-y=\"auto\"\n        for item in [1] key=item\n          row height=40\n            input value=draft aria-label=\"Field\"\n",
    );
    assert_eq!(writer(&windowed), [0, 0], "{windowed}");
    assert!(windowed.contains(" readonly"), "{windowed}");
    assert!(needs.iter().any(|p| p == "readonly"), "{needs:?}");
    // Seed: a reader receives the field's edits.
    let edit = "  action edit(value: string)\n    draft = value\n";
    let (read, _) = published(
        draft,
        edit,
        "      input input=edit aria-label=\"Field\"\n      text draft\n",
    );
    assert_eq!(writer(&read), [1, 1], "{read}");
    // Seed: a turn can change the bound value.
    let clear = "  action clear\n    draft = \"\"\n";
    let button = "      button press=clear\n        text \"Clear\"\n";
    let (turned, needs) = published(
        draft,
        clear,
        &format!("      input value=draft aria-label=\"Field\"\n{button}"),
    );
    assert_eq!(writer(&turned), [1, 1], "{turned}");
    assert!(turned.contains(" readonly"));
    assert!(needs.iter().any(|p| p == "readonly"), "{needs:?}");
}
