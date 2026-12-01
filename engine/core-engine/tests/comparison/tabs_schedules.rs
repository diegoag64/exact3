//! Tab panels in shapes and schedules the drawn family does not draw, each compared with
//! the current engine at every step (LLP 1190 C4).
use super::*;

/// The tablist of `tabs` tabs, each naming its panel and selected by the router.
fn tablist(tabs: usize) -> String {
    let mut s = String::from("      row role=\"tablist\"\n");
    for t in 0..tabs {
        writeln!(s, "        button role=\"tab\" aria-controls=\"panel-t{t}\" aria-selected=(nav.tab == \"t{t}\") press=pick(\"t{t}\") testId=\"tab-{t}\"\n          text \"T{t}\"").unwrap();
    }
    s
}

/// The routes of `tabs` tabs and the root's opening lines, with `state` declared.
fn opening(tabs: usize, state: &str) -> String {
    let mut s = String::from("routes nav\n");
    for t in 0..tabs {
        writeln!(s, "  tab t{t} \"{}\"", url(t)).unwrap();
    }
    s.push_str("  notfound\ncomponent App\n");
    s.push_str(state);
    s.push_str("  action pick(name: string)\n    nav = select(nav, name)\n  view\n    main navigationKey=`${top(nav).id}` navigationBack=\"back\" position=\"relative\" width=320 height=480\n");
    s
}

fn agrees(source: String, steps: Vec<Step>) {
    let drawn = Drawn { source, steps };
    let run = compare(&drawn).unwrap_or_else(|keys| panic!("refused: {keys:?}\n{}", drawn.source));
    let class = run.class();
    let other = run.other.or(run.summed).unwrap_or_default();
    assert!(class < 2, "class {class}: {other}\n{}", drawn.source);
}

/// The name admission gives a panel whose contents the expansion gave no arm of their own.
const UNWRAPPED: &str = "navigation.tab-panel-role";

/// A role spelled as a template of constants, which lowers to the literal `tabpanel` after
/// the expansion has decided which panels receive a content arm.
const CONSTANT_ROLE: &str = "`tab${\"panel\"}`";

/// What admission refuses of `source`.
fn missing(source: &str) -> Vec<String> {
    let plan = contract::compile(source).unwrap_or_else(|e| panic!("{e}\n{source}"));
    let admission = exact_core_link::admit(&plan).unwrap();
    admission.missing.into_keys().collect()
}

/// Listed panels holding a text and an `if` over their routes. Spelled with a constant
/// template the panels' contents get no arm, and admission refuses the plan by name;
/// spelled with the literal they are made at their tab's first selection.
#[test]
fn a_listed_panel_whose_role_is_a_constant_template_is_refused() {
    let listed = |role: &str| {
        let mut s = opening(
            2,
            "  state shown = true\n  action hide\n    shown = !shown\n",
        );
        s.push_str(&tablist(2));
        writeln!(s, "      button press=hide testId=\"hide\"\n        text \"Hide\"\n      for tab in nav.tabs key=tab.name\n        column role={role} id=`panel-${{tab.name}}` position=\"absolute\" inset=0\n          text `Head ${{tab.name}}` testId=`head-${{tab.name}}`\n          if shown\n            for entry in tab.stack key=entry.id\n              column navigationKey=`${{entry.id}}` position=\"absolute\" inset=0\n                text `Panel ${{entry.name}}` testId=`label-${{entry.name}}`").unwrap();
        s
    };
    assert_eq!(missing(&listed(CONSTANT_ROLE)), [UNWRAPPED]);
    agrees(
        listed("\"tabpanel\""),
        vec![
            Step::Waits("head-t1".into()),
            Step::Tab(1),
            Step::Shows("head-t1".into(), "Head t1".into()),
            Step::Tab(0),
            Step::Press("hide"),
            Step::Tab(1),
            Step::Press("hide"),
        ],
    );
}

/// The add-and-select fixture with its panels' container inside a one-item keyed `for`:
/// a tab added and selected in one action is made in that turn, nested as it is; a tab
/// added in one turn and selected in a later one is made when it is selected.
#[test]
fn a_nested_panel_added_and_selected_is_made_in_that_turn() {
    for select in ["\n    nav = select(nav, \"t2\")", ""] {
        let state = format!("  state shown = [\"t0\", \"t1\"]\n  action add\n    shown = [\"t0\", \"t1\", \"t2\"]{select}\n");
        let mut s = opening(3, &state);
        s.push_str(&tablist(3));
        s.push_str("      button press=add testId=\"add\"\n        text \"Add\"\n      for group in [\"g\"] key=group\n        column position=\"relative\" width=320 height=400\n          for tab in nav.tabs.filter(t => shown.includes(t.name)) key=tab.name\n            column position=\"absolute\" inset=0 role=\"tabpanel\" id=`panel-${tab.name}`\n              for entry in tab.stack key=entry.id\n                column navigationKey=`${entry.id}` position=\"absolute\" inset=0\n                  text `Panel ${entry.name}` testId=`label-${entry.name}`\n");
        agrees(
            s,
            vec![
                Step::Tab(1),
                Step::Tab(0),
                Step::Press("add"),
                Step::Tab(0),
                Step::Tab(2),
                Step::Tab(1),
            ],
        );
    }
}

/// The panels of `tabs` tabs in the family's recipe, each route holding its label, at
/// `indent`, drawn from `tabs_expr`.
fn panels(indent: &str, tabs_expr: &str, extra: &str) -> String {
    let mut s = String::new();
    writeln!(s, "{indent}for tab in {tabs_expr} key=tab.name\n{indent}  column position=\"absolute\" inset=0 role=\"tabpanel\" id=`panel-${{tab.name}}`\n{indent}    for entry in tab.stack key=entry.id\n{indent}      column navigationKey=`${{entry.id}}` position=\"absolute\" inset=0\n{indent}        text `Panel ${{entry.name}}` testId=`label-${{entry.name}}`").unwrap();
    s.push_str(extra);
    s
}

/// Two navigation roots, beside each other or one in the other's panel: the compiler
/// refuses either plan (a root is the app view's first element, outside any branch or
/// other root), so neither engine meets one.
#[test]
fn two_navigation_roots_are_refused_by_the_compiler() {
    let root = "column navigationKey=`${top(nav).id}` navigationBack=\"back\"";
    let beside = format!("{}      {root}\n        text \"b\"\n", opening(2, ""));
    let mut nested = opening(2, "");
    nested.push_str(&tablist(2));
    nested.push_str(&panels(
        "      ",
        "nav.tabs",
        &format!("              {root}\n                text \"inner\"\n"),
    ));
    for source in [beside, nested] {
        let refused = contract::compile(&source).err().map(|e| e.to_string());
        assert!(
            refused
                .as_ref()
                .is_some_and(|e| e.contains("lower-route-place")),
            "{refused:?}\n{source}"
        );
    }
}

/// A tablist nested inside a panel's route, its tabs naming the root's panels, beside
/// nodes whose role is `tabpanel` inside the route: the root reads its own first tablist
/// only, and a `tabpanel` inside a route is no panel of the root's, made with its route.
#[test]
fn a_tablist_inside_a_panel_is_not_the_roots() {
    let mut s = opening(3, "");
    s.push_str(&tablist(3));
    let mut inner = String::from(
        "              if entry.name == \"t1\"\n                row role=\"tablist\"\n",
    );
    for t in [2, 0] {
        writeln!(inner, "                  button role=\"tab\" aria-controls=\"panel-t{t}\" aria-selected=(nav.tab == \"t{t}\") press=pick(\"t{t}\") testId=\"inner-{t}\"\n                    text \"I{t}\"").unwrap();
    }
    inner.push_str("                column role=\"tabpanel\" id=\"inner-panel\"\n                  text \"Inner\" testId=\"inner-label\"\n");
    s.push_str(&panels("      ", "nav.tabs", &inner));
    agrees(
        s,
        vec![
            Step::Tab(1),
            Step::Press("inner-2"),
            Step::Tab(1),
            Step::Press("inner-0"),
            Step::Tab(2),
        ],
    );
}

/// The selected tab's panel removed from the list, then the list restored: its panel is
/// made again when it is selected again.
#[test]
fn the_selected_tab_removed_and_restored() {
    let mut s = opening(
        3,
        "  state shown = [\"t0\", \"t1\", \"t2\"]\n  action drop\n    shown = [\"t0\", \"t2\"]\n  action restore\n    shown = [\"t0\", \"t1\", \"t2\"]\n",
    );
    s.push_str(&tablist(3));
    s.push_str("      button press=drop testId=\"drop\"\n        text \"Drop\"\n      button press=restore testId=\"restore\"\n        text \"Restore\"\n");
    s.push_str(&panels(
        "      ",
        "nav.tabs.filter(t => shown.includes(t.name))",
        "",
    ));
    agrees(
        s,
        vec![
            Step::Tab(1),
            Step::Press("drop"),
            Step::Tab(2),
            Step::Press("restore"),
            Step::Tab(1),
            Step::Tab(0),
        ],
    );
}

/// The selected tab moved to the end of the panels' order and back.
#[test]
fn the_selected_tab_reordered() {
    let mut s = opening(
        3,
        "  state turned = false\n  action turn\n    turned = !turned\n",
    );
    s.push_str(&tablist(3));
    s.push_str("      button press=turn testId=\"turn\"\n        text \"Turn\"\n");
    s.push_str(&panels(
        "      ",
        "(turned ? nav.tabs.slice(1).concat(nav.tabs.slice(0, 1)) : nav.tabs)",
        "",
    ));
    agrees(
        s,
        vec![
            Step::Press("turn"),
            Step::Tab(1),
            Step::Press("turn"),
            Step::Tab(2),
            Step::Press("turn"),
            Step::Tab(0),
        ],
    );
}

/// A panel whose contents' initializer traps when the panel is made: the switch's turn is
/// refused on both engines and the panel waits on; once the initializer can run, the next
/// switch makes it.
#[test]
fn a_panel_whose_initializer_traps_is_refused_with_its_turn() {
    let mut s = opening(2, "  state size = -1\n  action shrink\n    size = 3\n");
    s.push_str(&tablist(2));
    s.push_str("      button press=shrink testId=\"shrink\"\n        text \"Shrink\"\n      for tab in nav.tabs key=tab.name\n        column position=\"absolute\" inset=0 role=\"tabpanel\" id=`panel-${tab.name}`\n          for entry in tab.stack key=entry.id\n            column navigationKey=`${entry.id}` position=\"absolute\" inset=0\n              if entry.name == \"t0\"\n                text \"Panel 0\" testId=\"label-0\"\n              if entry.name == \"t1\"\n                Big(size=size)\ncomponent Big\n  props\n    size: number\n  state rows = range(size)\n  view\n    text `${rows.length}` testId=\"big\"\n");
    // The first switch is the refused turn: the core answers as the current engine does,
    // and the panel's label is not found until the second.
    let plan = contract::compile(&s).unwrap();
    let mut core = Host::new(CoreEngine::new(&plan, 7, measured()).unwrap(), &plan);
    core.engine.open("/").unwrap();
    core.receive().unwrap();
    let tap = contract_difftest::script::Event::Tap("tab-1".into());
    let answer = case_input(&mut core, &tap);
    println!("refused switch: {answer:?}");
    assert!(!matches!(answer, Ok((_, Verdict::Accepted))), "{answer:?}");
    agrees(
        s,
        vec![
            Step::Tab(1),
            Step::Tab(0),
            Step::Press("shrink"),
            Step::Tab(1),
            Step::Tab(0),
        ],
    );
}

/// A route change by URL, Back and an open forward, each selecting a tab never made.
#[test]
fn a_route_change_by_url_back_and_forward_makes_a_never_made_tab() {
    let mut s = opening(
        4,
        "  action detail(path: string)\n    nav = push(nav, path)\n",
    );
    s.push_str(&tablist(4));
    s.push_str("      for tab in nav.tabs key=tab.name\n        column position=\"absolute\" inset=0 role=\"tabpanel\" id=`panel-${tab.name}`\n          for entry in tab.stack key=entry.id\n            column navigationKey=`${entry.id}` position=\"absolute\" inset=0\n              text `Panel ${entry.name}` testId=`label-${entry.name}`\n              if entry.name == \"t0\"\n                button press=detail(\"/d0\") testId=\"detail-0\"\n                  text \"Open\"\n");
    s = s.replace("  tab t0 \"/\"\n", "  tab t0 \"/\"\n    d0 \"/d0\"\n");
    agrees(
        s,
        vec![
            Step::Open(2),
            Step::Back,
            Step::Open(1),
            Step::Detail(0),
            Step::Back,
            Step::Open(3),
            Step::Back,
            Step::Open(0),
        ],
    );
}

/// A request a panel's selection gates, left pending and entered again, then answered.
#[test]
fn a_pending_request_in_a_panel_left_and_entered_again() {
    let mut s = opening(
        2,
        "  resource info = load() when nav.tab == \"t1\" as shape Info else empty()\n",
    );
    s = s.replace(
        "  notfound\n",
        "  notfound\nshape Info\n  value: string\nsource load() as shape Info\n  url \"https://tabs.example/info\"\n",
    );
    s.push_str(&tablist(2));
    s.push_str(&panels(
        "      ",
        "nav.tabs",
        "              if entry.name == \"t1\"\n                text `${pending(info)} ${info.value}` testId=\"pending\"\n",
    ));
    agrees(
        s,
        vec![
            Step::Tab(1),
            Step::Tab(0),
            Step::Tab(1),
            Step::Reply,
            Step::Tab(0),
            Step::Tab(1),
        ],
    );
}

/// A reply into a request only an unselected made panel reads, beside state its
/// contents own: the request is issued at boot, both engines accept its reply while
/// another panel is selected, and the panel shows the delivered value, with its state, when
/// it is selected again.
#[test]
fn a_reply_into_an_unselected_made_panel() {
    let mut s = opening(2, "  resource info = load() as shape Info else empty()\n");
    s = s.replace(
        "  notfound\n",
        "  notfound\nshape Info\n  value: string\nsource load() as shape Info\n  url \"https://tabs.example/info\"\n",
    );
    s.push_str(&tablist(2));
    s.push_str(&panels(
        "      ",
        "nav.tabs",
        "              if entry.name == \"t1\"\n                text `${pending(info)} ${info.value}` testId=\"loaded\"\n                Seen()\n",
    ));
    s.push_str("component Seen\n  state seen = 0\n  action see\n    seen = seen + 1\n  view\n    button press=see testId=\"see\"\n      text `${seen}`\n");
    agrees(
        s,
        vec![
            Step::Tab(1),
            Step::Shows("loaded".into(), "true ".into()),
            Step::Press("see"),
            Step::Tab(0),
            Step::Reply,
            Step::Tab(1),
            Step::Shows("loaded".into(), "false v".into()),
            Step::Shows("see".into(), "1".into()),
            Step::Press("see"),
        ],
    );
}

/// The text the node with this test id shows on a host, as its applied scene holds it.
fn shown(host: &mut Host<impl Engine + Deadlines>, id: &str) -> Option<String> {
    let node = generated::find(host, id)?;
    host.scene.content_name(node)
}

/// The corpus's statically declared panels: a counter whose initialiser reads state the
/// first tab changes before the counter's tab is first selected. Each named panel is
/// positioned here, so that the scene can order the route it holds.
fn static_panels() -> String {
    let source = include_str!("../../../../semantics/corpus/components/tab-panels.contract");
    let source = source.split("\ntest ").next().unwrap();
    source.replace(
        "role=\"tabpanel\" id=\"panel-",
        "position=\"relative\" role=\"tabpanel\" id=\"panel-",
    )
}

/// Statically declared panels, siblings under the navigation root, wait as listed ones do:
/// a panel's contents are initialised when its tab is first selected, from the state as it
/// is then, and keep that state when the tab is revisited.
#[test]
fn a_static_panel_is_initialised_at_its_first_selection() {
    let plan = contract::compile(&static_panels()).unwrap();
    let admission = exact_core_link::admit(&plan).unwrap();
    assert!(admission.missing.is_empty(), "{:?}", admission.missing);
    let (mut core, mut interim) = hosts(&plan, false).unwrap();
    let mut run = Run::default();
    open(&mut run, &mut core, &mut interim);
    let tap = |id: &str| contract_difftest::script::Event::Tap(id.into());
    let mut values = Vec::new();
    for id in ["bump", "tab-b"] {
        let answers = (
            format!("{:?}", case_input(&mut core, &tap(id))),
            format!("{:?}", case_input(&mut interim, &tap(id))),
        );
        run.compare(id, "answer", answers.0, answers.1);
        run.checkpoint(id, &mut core, &mut interim);
        values.push((shown(&mut core, "count"), shown(&mut interim, "count")));
    }
    println!("count after bump, then after selecting B (core, current): {values:?}");
    let two = Some("2".to_owned());
    assert_eq!(values[1], (two.clone(), two), "{:?}", run.other);
    assert_eq!(values[0], (None, None));
    // The rest of the corpus's schedule: the counter keeps its state over a revisit, and
    // removing the tablist makes the panels no tab names any longer.
    for id in ["inc", "tab-a", "bump", "tab-b", "remove-tabs"] {
        let answers = (
            format!("{:?}", case_input(&mut core, &tap(id))),
            format!("{:?}", case_input(&mut interim, &tap(id))),
        );
        run.compare(id, "answer", answers.0, answers.1);
        run.checkpoint(id, &mut core, &mut interim);
    }
    let three = Some("3".to_owned());
    assert_eq!(shown(&mut core, "count"), three);
    assert_eq!(shown(&mut interim, "count"), three);
    assert!(generated::find(&mut core, "third").is_some());
    assert!(run.class() < 2, "{:?}", run.other.or(run.summed));
}

/// A waiting panel's tab removed from the panels while another tab is selected, a third
/// then selected for the first time and the list restored: the restored panel waits again
/// and is made when its tab is selected. The panels stand at the root, or one level down,
/// each tab an occurrence kept inside its group's.
#[test]
fn a_waiting_tab_removed_and_restored() {
    for nested in [false, true] {
        let mut s = opening(
            4,
            "  state shown = [\"t0\", \"t1\", \"t2\", \"t3\"]\n  action drop\n    shown = [\"t0\", \"t2\", \"t3\"]\n  action restore\n    shown = [\"t0\", \"t1\", \"t2\", \"t3\"]\n",
        );
        s.push_str(&tablist(4));
        s.push_str("      button press=drop testId=\"drop\"\n        text \"Drop\"\n      button press=restore testId=\"restore\"\n        text \"Restore\"\n");
        let indent = match nested {
            true => {
                s.push_str("      for group in [\"g\"] key=group\n        column position=\"relative\" width=320 height=400\n");
                "          "
            }
            false => "      ",
        };
        s.push_str(&panels(
            indent,
            "nav.tabs.filter(t => shown.includes(t.name))",
            "",
        ));
        let shows = |t: usize| Step::Shows(format!("label-t{t}"), format!("Panel t{t}"));
        agrees(
            s,
            vec![
                Step::Waits("label-t1".into()),
                Step::Press("drop"),
                Step::Tab(2),
                shows(2),
                Step::Waits("label-t3".into()),
                Step::Press("restore"),
                Step::Waits("label-t1".into()),
                Step::Tab(1),
                shows(1),
                Step::Waits("label-t3".into()),
                Step::Tab(3),
                shows(3),
                Step::Tab(0),
            ],
        );
    }
}

/// A tablist listed from the router's tabs, with no tab saying which is selected, turned
/// about while two panels wait: the selection then makes each waiting panel before the one
/// it wants in the tabs' order as it stands, so the turned order makes the last tab's panel
/// with the middle one's, whether the tabs were turned in an earlier turn or by the action
/// that selects. The tablist and the panels stand at the root, or inside a one-item keyed
/// `for`, each tab and each panel an occurrence kept inside the group's.
#[test]
fn the_tabs_turned_about_while_panels_wait() {
    for (nested, at_once) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut s = opening(
            3,
            "  state turned = false\n  action turn\n    turned = !turned\n  action both(name: string)\n    turned = !turned\n    nav = select(nav, name)\n",
        );
        s.push_str("      button press=turn testId=\"turn\"\n        text \"Turn\"\n      button press=both(\"t1\") testId=\"both\"\n        text \"Both\"\n");
        let indent = match nested {
            true => {
                s.push_str("      for group in [\"g\"] key=group\n");
                "        "
            }
            false => "      ",
        };
        let order = "(turned ? nav.tabs.slice(2).concat(nav.tabs.slice(1, 2)).concat(nav.tabs.slice(0, 1)) : nav.tabs)";
        writeln!(s, "{indent}row role=\"tablist\"\n{indent}  for tab in {order} key=tab.name\n{indent}    button role=\"tab\" aria-controls=`panel-${{tab.name}}` press=pick(tab.name) testId=`tab-${{tab.name}}`\n{indent}      text tab.name").unwrap();
        writeln!(
            s,
            "{indent}column position=\"relative\" width=320 height=400"
        )
        .unwrap();
        s.push_str(&panels(&format!("{indent}  "), "nav.tabs", ""));
        let mut steps = vec![
            Step::Waits("label-t1".into()),
            Step::Waits("label-t2".into()),
        ];
        steps.extend(match at_once {
            true => vec![Step::Press("both")],
            false => vec![
                Step::Press("turn"),
                Step::Waits("label-t2".into()),
                Step::Press("tab-t1"),
            ],
        });
        steps.extend([
            Step::Shows("label-t1".into(), "Panel t1".into()),
            Step::Shows("label-t2".into(), "Panel t2".into()),
            Step::Press("turn"),
            Step::Press("tab-t0"),
            Step::Press("tab-t2"),
        ]);
        agrees(s, steps);
    }
}

/// The first tap of `id` on the core alone: its turn is refused, not accepted.
fn refused(source: &str, id: &str) {
    let plan = contract::compile(source).unwrap();
    let mut core = Host::new(CoreEngine::new(&plan, 7, measured()).unwrap(), &plan);
    core.engine.open("/").unwrap();
    core.receive().unwrap();
    let tap = contract_difftest::script::Event::Tap(id.into());
    let answer = case_input(&mut core, &tap);
    println!("refused selection: {answer:?}");
    assert!(!matches!(answer, Ok((_, Verdict::Accepted))), "{answer:?}");
}

/// A turn that selects and is refused after it made a panel: no tab says which is
/// selected, so selecting the last tab first makes the middle one's panel, and then the
/// last one's, whose initializer traps. The turn is refused whole on both engines: the
/// middle panel waits as it did, a turn that stands makes it when its tab is selected, and
/// the last one's once its initializer can run.
#[test]
fn a_refused_turn_that_made_a_panel_leaves_it_waiting() {
    let mut s = opening(3, "  state size = -1\n  action shrink\n    size = 3\n");
    s.push_str("      row role=\"tablist\"\n");
    for t in 0..3 {
        writeln!(s, "        button role=\"tab\" aria-controls=\"panel-t{t}\" press=pick(\"t{t}\") testId=\"tab-{t}\"\n          text \"T{t}\"").unwrap();
    }
    s.push_str("      button press=shrink testId=\"shrink\"\n        text \"Shrink\"\n");
    s.push_str(&panels(
        "      ",
        "nav.tabs",
        "              if entry.name == \"t2\"\n                Big(size=size)\n",
    ));
    s.push_str("component Big\n  props\n    size: number\n  state rows = range(size)\n  view\n    text `${rows.length}` testId=\"big\"\n");
    refused(&s, "tab-2");
    agrees(
        s,
        vec![
            Step::Tab(2),
            Step::Waits("label-t1".into()),
            Step::Waits("label-t2".into()),
            Step::Press("shrink"),
            Step::Tab(1),
            Step::Shows("label-t1".into(), "Panel t1".into()),
            Step::Waits("label-t2".into()),
            Step::Tab(2),
            Step::Shows("big".into(), "3".into()),
            Step::Tab(0),
        ],
    );
}

/// A turn refused after it rendered the tabs as selected otherwise: each tab is an
/// occurrence kept inside a one-item keyed `for` and says it is selected by state of its
/// own, apart from the route, and the made first panel shows, while the last tab is marked,
/// contents whose initializer traps. Marking the last tab renders the tabs and is then
/// refused, so what that turn read of them is dropped with it: a switch to the third tab,
/// which renders no tab again, makes the third panel alone, and the last one's still waits.
#[test]
fn a_refused_turn_drops_what_it_read_of_the_tabs() {
    let mut s = opening(
        4,
        "  state size = -1\n  state chosen = \"t1\"\n  action mark(name: string)\n    chosen = name\n  action shrink\n    size = 3\n",
    );
    s.push_str("      button press=mark(\"t3\") testId=\"mark\"\n        text \"Mark\"\n      button press=shrink testId=\"shrink\"\n        text \"Shrink\"\n");
    s.push_str("      for group in [\"g\"] key=group\n");
    let indent = "        ";
    writeln!(s, "{indent}row role=\"tablist\"\n{indent}  for tab in nav.tabs key=tab.name\n{indent}    button role=\"tab\" aria-controls=`panel-${{tab.name}}` aria-selected=(chosen == tab.name) press=pick(tab.name) testId=`tab-${{tab.name}}`\n{indent}      text tab.name").unwrap();
    writeln!(
        s,
        "{indent}column position=\"relative\" width=320 height=400"
    )
    .unwrap();
    s.push_str(&panels(
        &format!("{indent}  "),
        "nav.tabs",
        "                  if entry.name == \"t0\"\n                    if chosen == \"t3\"\n                      Big(size=size)\n",
    ));
    s.push_str("component Big\n  props\n    size: number\n  state rows = range(size)\n  view\n    text `${rows.length}` testId=\"big\"\n");
    refused(&s, "mark");
    agrees(
        s,
        vec![
            Step::Waits("label-t2".into()),
            Step::Waits("label-t3".into()),
            Step::Press("mark"),
            Step::Waits("label-t2".into()),
            Step::Waits("label-t3".into()),
            Step::Press("tab-t2"),
            Step::Shows("label-t2".into(), "Panel t2".into()),
            Step::Waits("label-t3".into()),
            Step::Press("shrink"),
            Step::Press("mark"),
            Step::Press("tab-t3"),
            Step::Shows("label-t3".into(), "Panel t3".into()),
            Step::Press("tab-t0"),
        ],
    );
}

/// Two statically declared panels under a navigation root whose state selects them, the
/// first tab selected: the first panel's role a literal, the second's as `second` spells
/// it, the second panel under `under` where that is given, holding `inside`.
fn spelled(state: &str, under: Option<&str>, second: &str, inside: &str) -> String {
    let mut s = String::from("component App\n  state selected = \"a\"\n");
    s.push_str(state);
    s.push_str("  action pick(name: string)\n    selected = name\n  view\n    main navigationKey=selected navigationBack=\"back\" position=\"relative\" width=320 height=480\n      row role=\"tablist\"\n");
    for t in ["a", "b"] {
        writeln!(s, "        button role=\"tab\" aria-controls=\"panel-{t}\" aria-selected=(selected == \"{t}\") press=pick(\"{t}\") testId=\"tab-{t}\"\n          text \"{t}\"").unwrap();
    }
    s.push_str("      column position=\"relative\" role=\"tabpanel\" id=\"panel-a\"\n        column navigationKey=\"a\"\n          text \"A\" height=20 testId=\"a-body\"\n");
    let indent = match under {
        Some(condition) => {
            writeln!(s, "      if {condition}").unwrap();
            "        "
        }
        None => "      ",
    };
    writeln!(
        s,
        "{indent}column position=\"relative\" role={second} id=\"panel-b\""
    )
    .unwrap();
    for line in inside.lines() {
        writeln!(s, "{indent}  {line}").unwrap();
    }
    s
}

/// Whether each engine finds `id` at the opening and after each of `taps`, as `(core,
/// current)`; every step is compared as a schedule's is, and the two must agree.
fn finds(source: &str, taps: &[&'static str], id: &str) -> Vec<(bool, bool)> {
    assert_eq!(missing(source), [""; 0], "{source}");
    let plan = contract::compile(source).unwrap();
    let (mut core, mut interim) = hosts(&plan, false).unwrap();
    let mut run = Run::default();
    open(&mut run, &mut core, &mut interim);
    let mut found = vec![(
        generated::find(&mut core, id).is_some(),
        generated::find(&mut interim, id).is_some(),
    )];
    for tap in taps {
        let event = contract_difftest::script::Event::Tap((*tap).into());
        let answers = (
            format!("{:?}", case_input(&mut core, &event)),
            format!("{:?}", case_input(&mut interim, &event)),
        );
        run.compare(tap, "answer", answers.0, answers.1);
        run.checkpoint(tap, &mut core, &mut interim);
        found.push((
            generated::find(&mut core, id).is_some(),
            generated::find(&mut interim, id).is_some(),
        ));
    }
    println!("{id} found (core, current) at the opening and after {taps:?}: {found:?}");
    assert!(run.class() < 2, "{:?}\n{source}", run.other.or(run.summed));
    found
}

/// Two statically declared panels, the second holding a keyed route, the first selected.
/// With the second's role a constant template its contents get no arm, the only region is
/// the first panel's and the core would mount the second's contents at boot: admission
/// refuses the plan by name. With the literal role the second panel waits on both engines
/// and is made when its tab is selected.
#[test]
fn a_static_panel_whose_role_is_a_constant_template_is_refused() {
    let inside = "column navigationKey=\"b\"\n  text \"B\" height=20 testId=\"b-body\"\n";
    assert_eq!(
        missing(&spelled("", None, CONSTANT_ROLE, inside)),
        [UNWRAPPED]
    );
    let literal = spelled("", None, "\"tabpanel\"", inside);
    let found = finds(&literal, &["tab-b", "tab-a"], "b-body");
    assert_eq!(found, [(false, false), (true, true), (true, true)]);
}

/// The second panel under `if available`, its one child an `if ready` over its route and
/// label; one action sets `available` and selects it while `ready` is false. With a
/// constant-template role the current engine takes that `if` for the arm the expansion did
/// not make and shows its first branch: admission refuses the plan by name, in a plan
/// that carries no property too. With the literal role the authored `if` stands inside the
/// expansion's arm, and neither engine shows the label until `ready` is set.
#[test]
fn a_panel_whose_only_child_is_a_conditional_is_refused_under_a_constant_role() {
    let state = "  state available = false\n  state ready = false\n  action go\n    available = true\n    selected = \"b\"\n  action make\n    ready = true\n";
    let inside =
        "if ready\n  column navigationKey=\"b\"\n    text \"B\" height=20 testId=\"b-label\"\n";
    let with = |role: &str| {
        spelled(state, Some("available"), role, inside).replace(
            "      row role=\"tablist\"\n",
            "      button press=go testId=\"go\"\n        text \"Go\"\n      button press=make testId=\"make\"\n        text \"Make\"\n      row role=\"tablist\"\n",
        )
    };
    assert_eq!(missing(&with(CONSTANT_ROLE)), [UNWRAPPED]);
    let found = finds(&with("\"tabpanel\""), &["go", "make"], "b-label");
    assert_eq!(found, [(false, false), (false, false), (true, true)]);
    // No tablist and no carried property: the panel is made at boot.
    let bare = |role: &str| {
        format!("component App\n  state selected = \"a\"\n  state ready = false\n  action make\n    ready = true\n  view\n    main navigationKey=selected navigationBack=\"back\" position=\"relative\" width=320 height=480\n      button press=make testId=\"make\"\n        text \"Make\"\n      column position=\"relative\" role={role}\n        if ready\n          text \"B\" height=20 testId=\"b-label\"\n")
    };
    assert_eq!(missing(&bare(CONSTANT_ROLE)), [UNWRAPPED]);
    let found = finds(&bare("\"tabpanel\""), &["make"], "b-label");
    assert_eq!(found, [(false, false), (true, true)]);
}

/// Two tablists in keyed rows, each row one node: the first names both panels and holds
/// them, the second names only the first panel. The root reads the first tablist, so the
/// second panel waits while that one names it. Turning the two rows about renders neither
/// again and changes no cell the selection reads, and the first tablist then names the
/// first panel alone: the second panel is one no tab names, and both engines make it in
/// that turn.
#[test]
fn a_reorder_alone_makes_a_panel_the_first_tablist_no_longer_names() {
    let mut s = opening(
        2,
        "  state turned = false\n  action turn\n    turned = !turned\n",
    );
    s.push_str("      button press=turn testId=\"turn\"\n        text \"Turn\"\n      for part in (turned ? [\"one\", \"both\"] : [\"both\", \"one\"]) key=part\n        column position=\"relative\" width=320\n          row role=\"tablist\"\n            for tab in nav.tabs.filter(t => part == \"both\" || t.name == \"t0\") key=tab.name\n              button role=\"tab\" aria-controls=`panel-${tab.name}` aria-selected=(nav.tab == tab.name) press=pick(tab.name) testId=`tab-${part}-${tab.name}`\n                text tab.name\n          column position=\"relative\" width=320 height=200\n");
    s.push_str(&panels(
        "            ",
        "nav.tabs.filter(t => part == \"both\")",
        "",
    ));
    agrees(
        s,
        vec![
            Step::Waits("label-t1".into()),
            Step::Press("turn"),
            Step::Shows("label-t1".into(), "Panel t1".into()),
            Step::Press("turn"),
            Step::Press("tab-both-t1"),
            Step::Press("tab-one-t0"),
        ],
    );
}
