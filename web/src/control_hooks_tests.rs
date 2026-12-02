use super::*;

#[test]
fn seeded_control_hooks_require_each_anchor_exactly_once() {
    let plan = contract::compile(
        &include_str!("../tests/fixtures/native-checkbox.contract")
            .replace("input=keep", "input=keep change=keep"),
    )
    .unwrap();
    let plan = Plan::new(&plan);
    let mut hooks = Hooks::for_plan(&plan, &plan, false, false);
    // A `for` holds the checkbox, so a removal retires it.
    assert!(hooks.removable);
    let rows = hooks.rows("dropPins(node);", false);
    assert!(rows
        .remove()
        .contains("controlDrop(node);dropPins(node);node.remove();"));
    hooks.removable = false;
    let rows = hooks.rows("dropPins(node);", false);
    assert!(rows.remove().contains("dropPins(node);node.remove();"));
    assert!(!rows.remove().contains("controlDrop("));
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

#[test]
fn single_line_writer_follows_managed_controls() {
    let actions = "  state draft = \"\"\n  action edit(v: string)\n    draft = v\n";
    for (fields, single, direct) in [
        ("input value=draft input=edit", true, true),
        // A text field read only by `change` is outside admission: the reference writer.
        ("input value=draft change=edit", false, false),
        ("input value=draft input=edit\n      textarea", true, true),
        (
            "input value=draft input=edit\n      textarea value=draft input=edit",
            false,
            false,
        ),
        (
            "input value=draft input=edit\n      input type=\"checkbox\" checked=(draft == \"\")",
            false,
            false,
        ),
    ] {
        let fields = fields
            .lines()
            .map(|line| format!(r#"{line} aria-label="Field""#))
            .collect::<Vec<_>>()
            .join("\n");
        let source = format!("component App\n{actions}  view\n    column\n      {fields}\n");
        let plan = contract::compile(&source).unwrap();
        let plan = Plan::new(&plan);
        let hooks = Hooks::for_plan(&plan, &plan, false, false);
        assert_eq!(hooks.single_line(), single, "{fields}");
        assert_eq!(
            hooks.activation().unwrap().contains("function textSync("),
            direct,
            "{fields}"
        );
    }
}

/// Every part of the writer only one fact a page's fields declare can reach, by the fact that
/// selects it (LLP 1172.011.000 §7), as a text field's writer prints it. A part another fact
/// respells lists each spelling.
const GATED: [(&str, &[&[&str]]); 6] = [
    (
        "removable",
        &[
            &["controlDrop(node);"],
            &["controlDrop(child);"],
            &["function controlDrop("],
            &["if(n._retired)return 'Dropped';"],
            &["if(!n.isConnected||!r.contains(n))return 'Dropped';"],
            &[
                "if(r.contains(n))controlRepair(n);",
                "if(r.contains(n)&&!(n._offer&&!run))controlRepair(n);",
            ],
            &["compositionstart',()=>{if(n._retired||!r.contains(n))return;"],
            &["if(n._retired||!r.contains(n)){n.composing=false;"],
            &["if(!n._hold||n._retired||!r.contains(n))return;"],
        ],
    ),
    ("disabled", &[&[":disabled"]]),
    ("inert", &[&["[inert],[inert] *"]]),
    ("change", &[&["if(e.type==='change')n._owed=false;"]]),
    (
        "unread_row",
        &[
            &["if(!n._input&&!n._change){if("],
            &["if(n._input||n._change){"],
            &["continue;}controlRepair(n);}"],
        ],
    ),
    (
        "many",
        &[
            &["const active=document.activeElement,pending=[];let last;"],
            &["if(n===active)last=item;else pending.push(item);"],
            &["if(last)pending.push(last);"],
        ],
    ),
];

/// Whether a script links a part in any of its spellings.
fn links(script: &str, part: &[&str]) -> bool {
    part.iter().any(|spelling| script.contains(spelling))
}

/// The facts some of whose parts a script links.
fn gated(script: &str) -> Vec<&'static str> {
    GATED
        .iter()
        .filter(|(_, parts)| parts.iter().any(|part| links(script, part)))
        .map(|(fact, _)| *fact)
        .collect()
}

/// A fact's parts a script does not link, by their first spelling.
fn missing(fact: &str, script: &str) -> Vec<&'static str> {
    let (_, parts) = GATED.iter().find(|(name, _)| *name == fact).unwrap();
    parts
        .iter()
        .filter(|part| !links(script, part))
        .map(|part| part[0])
        .collect()
}

fn fixture(name: &str) -> (String, exact_plan::Plan) {
    let app = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../apps/web-fixture")
        .join(name);
    let dir = tempfile::tempdir().unwrap();
    let result = crate::build(&crate::Build {
        app: app.clone(),
        out: dir.path().join("site"),
        development: false,
        fragment: None,
    });
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let html = std::fs::read_to_string(dir.path().join("site/index.html")).unwrap();
    let source = std::fs::read_to_string(app.join("app.contract")).unwrap();
    (html, contract::compile(&source).unwrap())
}

/// saves has one field, never removed, disabled or made inert, and read by `input`. The
/// reference writer, which a page outside admission takes, links none of the gated parts for
/// its plan. Each seed forces one fact true on saves's own plan, and the same check finds every
/// one of that fact's parts, and no other fact's, in the writer the hooks then render. saves
/// itself is admitted to ordered early input (LLP 1172.011.000 §9): the admitted writer is not
/// cut by these facts, and its page links retirement and the closed field's door.
#[test]
fn seeded_saves_links_no_part_its_field_cannot_reach() {
    let (html, compiled) = fixture("saves");
    assert_eq!(gated(&html), ["removable", "disabled", "inert"]);
    let plan = Plan::new(&compiled);
    let reference = || {
        let mut hooks = Hooks::for_plan(&plan, &plan, false, false);
        assert!(!hooks.ordinary, "saves is admitted");
        hooks.ordinary = true;
        hooks
    };
    let writer = |hooks: &Hooks| {
        let rows = hooks.rows("", false);
        [
            hooks.activation().unwrap(),
            hooks.bootstrap(true, false).unwrap(),
            rows.listeners.clone(),
            rows.remove(),
            rows.drop_child().to_owned(),
        ]
        .concat()
    };
    assert_eq!(gated(&writer(&reference())), Vec::<&str>::new());
    let seeds: [(&str, fn(&mut Hooks)); 6] = [
        ("removable", |hooks| hooks.removable = true),
        ("disabled", |hooks| hooks.disabled = true),
        ("inert", |hooks| hooks.inert = true),
        ("change", |hooks| hooks.change = true),
        ("unread_row", |hooks| hooks.unread_row = true),
        ("many", |hooks| hooks.many = true),
    ];
    for (fact, force) in seeds {
        let mut hooks = reference();
        force(&mut hooks);
        let script = writer(&hooks);
        assert_eq!(
            missing(fact, &script),
            Vec::<&str>::new(),
            "{fact} forced true"
        );
        assert_eq!(
            gated(&script),
            [fact],
            "{fact} forced true links no other fact's part"
        );
    }
    // With `change` also true, the finally-repair keeps an awaited offer: its second spelling.
    let mut hooks = reference();
    (hooks.removable, hooks.change) = (true, true);
    let script = writer(&hooks);
    assert!(script.contains("if(r.contains(n)&&!(n._offer&&!run))controlRepair(n);"));
    assert_eq!(missing("removable", &script), Vec::<&str>::new());
    assert_eq!(gated(&script), ["removable", "change"]);
}

/// The binding graph is selected by a control only the row patcher writes, or by a component's
/// local state that can unmount, not by a text field alone. clock's only control is a read text field, and its page links no row builder; a page
/// with a checkbox does. Seed: selecting by every control that writes selects the graph for clock.
#[test]
fn seeded_text_field_alone_links_no_binding_graph() {
    let builders = |html: &str| {
        [
            "function region(",
            "function kept(",
            "function shapeSameInputs(",
        ]
        .map(|builder| html.contains(builder))
    };
    let (clock, compiled) = fixture("clock");
    assert_eq!(builders(&clock), [false; 3]);
    let (checkbox, _) = published(
        "  state on = false\n",
        "  action flip\n    on = !on\n",
        "      input type=\"checkbox\" checked=on aria-label=\"On\"\n      button press=flip\n        text \"Flip\"\n",
    );
    // A shape's records link the input comparison; this page has none.
    assert_eq!(builders(&checkbox), [true, true, false], "{checkbox}");
    let plan = Plan::new(&compiled);
    assert!(!crate::bindings::selection(&plan).1);
    assert!(crate::bindings::selection_by(&plan, crate::projection::nodes::controlled).1);
    // A component's local state under an `if` lives in its instance, which the graph keeps and
    // retires with the arm. Seed: selecting by a discrete control alone leaves it to the session.
    let editor = contract::compile(&page(
        "",
        "      if shown\n        Editor()\n",
        "component Editor\n  state draft = \"A\"\n  action edit(v: string)\n    draft = v\n  view\n    input value=draft input=edit aria-label=\"Draft\"\n",
    ))
    .unwrap();
    let editor = Plan::new(&editor);
    assert!(crate::bindings::selection(&editor).1);
    assert!(!crate::bindings::selection_by(&editor, crate::projection::nodes::discrete_control).1);
}

const NOTE_SOURCES: &str = "shape Note\n  id: string\n  title: string\n\nsource rename(title: string) as shape Note\n  url \"https://feed.example/notes\"\n  method \"PATCH\"\n  body json\n\nsource load() as shape Note\n  url \"https://feed.example/note\"\n\n";
const FIELD: &str = "input value=draft input=edit aria-label=\"Draft\"";

/// A page of one component around `view`, with a toggle and a lock to condition on, and, on a
/// page with no routes, a mutation and a resource. A routed release lowers inputs only on a page
/// with no mutation.
fn page(routes: &str, view: &str, components: &str) -> String {
    let (sources, requests, send) = if routes.is_empty() {
        (
            NOTE_SOURCES,
            "  mutation saved as shape Note\n  resource note = load() as shape Note else empty()\n",
            "  action send\n    send saved = rename(draft)\n",
        )
    } else {
        ("", "", "")
    };
    format!(
        "{routes}{sources}component App\n  state draft = \"A\"\n  state shown = true\n  state locked = false\n{requests}  derive open = draft != \"x\"\n  action edit(v: string)\n    draft = v\n  action toggle\n    shown = not shown\n    locked = not locked\n{send}  view\n    column\n      button press=toggle\n        text \"Toggle\"\n{view}{components}"
    )
}

/// The five facts, read from `Hooks::for_plan` over the plan the emitter writes rows from: a
/// routed release lowers its inputs (`routes::lowered_inputs`), any other page writes the
/// authored plan.
fn facts(source: &str, fragment: bool, development: bool) -> [bool; 5] {
    let compiled = contract::compile(source).unwrap_or_else(|e| panic!("{e:?}\n{source}"));
    let mut plan = Plan::new(&compiled);
    plan.facts.development = development;
    let hooks = if plan.router.is_some() {
        let (lowered, inputs) = crate::routes::lowered_inputs(&plan, development);
        let mut rows = Plan::new(&lowered);
        rows.facts.route_inputs = inputs;
        Hooks::for_plan(&plan, &rows, false, fragment)
    } else {
        Hooks::for_plan(&plan, &plan, false, fragment)
    };
    assert!(hooks.selected, "{source}");
    [
        hooks.removable,
        hooks.many,
        hooks.disabled,
        hooks.inert,
        hooks.unread_row,
    ]
}

/// Each fact is read from the page's structure and is false only where the structure makes its
/// parts unreachable: what a region's condition reads is never asked.
#[test]
fn structural_facts_read_each_page_shape() {
    let under = |head: &str| format!("      {head}\n        {FIELD}\n");
    let editor = "component Editor\n  state draft = \"A\"\n  action edit(v: string)\n    draft = v\n  view\n    input value=draft input=edit aria-label=\"Draft\"\n";
    let window = format!("      list virtualized=true estimated-item-height=40 appearance=\"none\" display=\"block\" height=120 overflow-y=\"auto\"\n        for item in [1] key=item\n          row height=40\n            {FIELD}\n");
    let tabs = "routes nav\n  tab home \"/\"\n  tab other \"/other\"\n\n";
    let select = "      select value=draft input=edit aria-label=\"Choice\"\n        option \"A\" value=\"A\"\n        option \"B\" value=\"B\"\n";
    let unread = "      input value=draft readonly=false aria-label=\"Unread\"\n";
    let one = format!("      {FIELD}\n");
    // [removable, many, disabled, inert, unread_row]
    #[rustfmt::skip]
    let shapes: Vec<(&str, String, bool, bool, [bool; 5])> = vec![
        ("one unconditional field", page("", &one, ""), false, false, [false, false, false, false, false]),
        ("the same field in a fragment", page("", &one, ""), true, false, [true, true, true, true, false]),
        ("if over state", page("", &under("if shown"), ""), false, false, [true, true, false, false, false]),
        ("if over a derive", page("", &under("if open"), ""), false, false, [true, true, false, false, false]),
        ("match over a mutation's slot", page("", &format!("      match saved\n        case none\n          {FIELD}\n        case some(n)\n          text n.title\n"), ""), false, false, [true, true, false, false, false]),
        ("if not pending(mutation)", page("", &under("if not pending(saved)"), ""), false, false, [true, true, false, false, false]),
        ("if failed(mutation)", page("", &under("if failed(saved)"), ""), false, false, [true, true, false, false, false]),
        ("if pending(resource with no arguments)", page("", &under("if pending(note)"), ""), false, false, [true, true, false, false, false]),
        ("for over an unchanging list", page("", &format!("      for i in [1, 2] key=i\n        {FIELD}\n"), ""), false, false, [true, true, false, false, false]),
        ("a list window", page("", &window, ""), false, false, [true, true, false, false, false]),
        ("two unconditional fields", page("", &format!("{one}{one}"), ""), false, false, [false, true, false, false, false]),
        ("a component once, unconditionally", page("", "      Editor()\n", editor), false, false, [false, false, false, false, false]),
        ("a component at two sites", page("", "      Editor()\n      Editor()\n", editor), false, false, [false, true, false, false, false]),
        ("a component under if", page("", "      if shown\n        Editor()\n", editor), false, false, [true, true, false, false, false]),
        ("a disabled property", page("", &format!("      {FIELD} disabled=locked\n"), ""), false, false, [false, false, true, false, false]),
        ("an inert property", page("", &format!("      column inert=locked\n        {FIELD}\n"), ""), false, false, [false, false, false, true, false]),
        ("an unread editable field", page("", unread, ""), false, false, [false, false, false, false, true]),
        ("a routed text field, release", page(tabs, &one, ""), false, false, [true, true, false, true, false]),
        // One routed select is admitted (LLP 1172.011.000 §9) and keeps its reader. Beside a
        // second control on its slot the page is outside admission, and release lowers both.
        ("a routed select, release", page(tabs, select, ""), false, false, [true, true, false, true, false]),
        ("two routed selects on one slot, release", page(tabs, &format!("{select}{select}"), ""), false, false, [true, true, false, true, true]),
        ("a routed select, development", page(tabs, select, ""), false, true, [true, true, false, true, false]),
    ];
    let mut wrong = vec![];
    for (name, source, fragment, development, expected) in &shapes {
        let read = facts(source, *fragment, *development);
        if read != *expected {
            wrong.push(format!("{name}: expected {expected:?}, read {read:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Whether this test's own walk finds a node held by a conditional construct: a router, a region
/// arm among its ancestors, or a list window.
fn held(plan: &Plan, node: &exact_plan::NodesRow) -> bool {
    let mut at = (node.parent, node.arm);
    loop {
        match at {
            (_, Some(_)) => return true,
            (Some(id), None) => {
                let parent = plan.node(id);
                at = (parent.parent, parent.arm);
            }
            (None, None) => break,
        }
    }
    plan.router.is_some() || crate::list_window::contains_node(plan, node)
}

/// A page's judgement: none when it links no control writer; whether it links retirement; an
/// error when it does not while this test's walk finds a managed control a conditional construct
/// holds.
fn retired(plan: &Plan, html: &str) -> Option<Result<bool, ()>> {
    if !html.contains("function controlRepair(") {
        return None;
    }
    if html.contains("function controlDrop(") {
        return Some(Ok(true));
    }
    let conditional = plan.view_nodes().any(|(site, node)| {
        crate::regions::included(plan, node.parent, node.arm)
            && row_kind(plan, site, &node) != 0
            && held(plan, &node)
    });
    Some(if conditional { Err(()) } else { Ok(false) })
}

/// The judgement refuses a page whose field an `if` holds once its retirement is taken out, as a
/// writer that read the fact from what the condition reads would print it.
#[test]
fn seeded_judgement_refuses_a_held_field_without_retirement() {
    let state = "  state draft = \"A\"\n  state shown = true\n";
    let actions = "  action edit(v: string)\n    draft = v\n  action hide\n    shown = false\n";
    let view = format!(
        "      if shown\n        {FIELD}\n      button press=hide\n        text \"Hide\"\n"
    );
    let (html, _) = published(state, actions, &view);
    let compiled = contract::compile(&format!(
        "component App\n{state}{actions}  view\n    column\n{view}"
    ))
    .unwrap();
    let plan = Plan::new(&compiled);
    assert_eq!(retired(&plan, &html), Some(Ok(true)));
    let seeded = html.replace("function controlDrop(", "function controlKept(");
    assert_eq!(retired(&plan, &seeded), Some(Err(())));
}

/// Over every app under `apps/` that publishes, a page that links the control writer but not its
/// retirement has no managed control a conditional construct holds, by this test's own walk of
/// the plan. The walk counts the pages it judged and fails under a floor.
#[test]
#[ignore = "hourly: every app's control retirement (publishes each app with a writer)"]
fn every_page_without_retirement_holds_its_controls_unconditionally() {
    let apps = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps");
    let mut manifests = vec![];
    let mut dirs = vec![apps];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() && path.file_name().is_some_and(|n| n != "node_modules") {
                dirs.push(path);
            } else if path.file_name().is_some_and(|n| n == "app.json")
                && dir.join("app.contract").exists()
            {
                manifests.push(dir.clone());
            }
        }
    }
    manifests.sort();
    let (mut published, mut judged, mut kept, mut wrong) = (0, 0, 0, vec![]);
    for app in &manifests {
        let Ok(compiled) =
            contract::compile(&std::fs::read_to_string(app.join("app.contract")).unwrap())
        else {
            continue;
        };
        let plan = Plan::new(&compiled);
        // A page with no control that writes links no writer, so there is nothing to judge.
        if !crate::projection::nodes::controlled(&plan) {
            continue;
        }
        let out = tempfile::tempdir().unwrap();
        let result = crate::build(&crate::Build {
            app: app.clone(),
            out: out.path().join("site"),
            development: false,
            fragment: None,
        });
        if result.exit_code != 0 {
            continue;
        }
        published += 1;
        let mut pages = vec![out.path().join("site")];
        while let Some(dir) = pages.pop() {
            for entry in std::fs::read_dir(&dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    pages.push(path);
                    continue;
                }
                if path.extension().is_none_or(|e| e != "html") {
                    continue;
                }
                match retired(&plan, &std::fs::read_to_string(&path).unwrap()) {
                    None => continue,
                    Some(Ok(retires)) => kept += usize::from(retires),
                    Some(Err(())) => wrong.push(format!("{} {}", app.display(), path.display())),
                }
                judged += 1;
            }
        }
    }
    eprintln!("apps {} with a writer published {published}, pages judged {judged}, with retirement {kept}", manifests.len());
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(
        published >= 15 && judged >= 40 && kept >= 30,
        "{published} {judged} {kept}"
    );
}
