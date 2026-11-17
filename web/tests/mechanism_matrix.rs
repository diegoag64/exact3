//! Independently selected emitter mechanisms, their selection sites and minimal inputs.
use serde_json::json;
use std::{fs, path::Path, time::Instant};
struct Mechanism {
    name: &'static str,
    selection: &'static str,
    pre: String,
    declarations: String,
    view: String,
    post: String,
    value: &'static str,
    read: &'static str,
}
fn row(
    name: &'static str,
    selection: &'static str,
    pre: &str,
    declarations: &str,
    view: &str,
    value: &'static str,
) -> Mechanism {
    Mechanism {
        name,
        selection,
        pre: pre.into(),
        declarations: declarations.into(),
        view: view.into(),
        post: String::new(),
        value,
        read: "text",
    }
}
fn mechanisms() -> Vec<Mechanism> {
    let mut rows = vec![
        row("resource", "resource.rs:live; sources.rs:extended", "source get@() as shape string[]\n  url \"https://matrix.example/rows\"\n", "  resource @ = get@() when false as shape string[] else empty()\n  action refresh@\n    refresh @\n", "      text @.join(\",\") testId=\"@\"\n      button press=refresh@\n        text \"Refresh\"\n", ""),
        row("keyed-resource", "sources.rs:keyed", "source get@(id: string) as shape string\n  url \"https://matrix.example/rows/{id}\"\n", "  state ids@ = [\"a\"]\n  resource @ = get@(id) for id in ids@ as shape string\n  action refresh@\n    refresh @\n", "      text @.join(\",\") testId=\"@\"\n      button press=refresh@\n        text \"Refresh\"\n", ""),
        row("modal-command", "commands.rs:enabled; commands.rs:ROWS(showModal)", "", "  action reveal@\n    showModal(\"dialog@\")\n", "      button press=reveal@\n        text \"Reveal\"\n      dialog id=\"dialog@\"\n        text \"Modal\" testId=\"@\"\n", "Modal"),
        row("numeric-derive", "bindings.rs:selection; derive.rs:validation", "", "  state n@ = 1\n  derive @ = 10 / n@\n  action edit@\n    n@ = 2\n", "      text `${@}` testId=\"@\"\n      input submit=edit@ aria-label=\"Numeric\"\n", "10"),
        row("list-derive", "bindings.rs:selection; derive.rs:call", "", "  state n@ = 2\n  derive @ = range(n@)\n  action edit@\n    n@ = 3\n", "      text @.join(\",\") testId=\"@\"\n      input submit=edit@ aria-label=\"List\"\n", "0,1"),
        row("trapping-derive", "derive.rs:validation (unread root)", "", "  state n@ = 1\n  derive trap@ = 10 / n@\n  action edit@\n    n@ = 0\n", "      text `${n@}` testId=\"@\"\n      input submit=edit@ aria-label=\"Trap\"\n", "1"),
        row(
            "native-readonly",
            "props.rs:Editable; props.rs:live",
            "",
            "  state @ = false\n  action edit@\n    @ = not @\n",
            "      input readonly=@ aria-label=\"Draft\"\n      button press=edit@\n        text \"Toggle\"\n      text `${@}` testId=\"@\"\n",
            "false",
        ),
        row(
            "desktop-menu-hint",
            "props.rs:MenuPlacement",
            "",
            "  state @ = 0\n  action edit@\n    @ = @ + 1\n",
            "      button -exact-menu=\"file\" press=edit@\n        text `${@}` testId=\"@\"\n",
            "0",
        ),
        row(
            "native-separator",
            "nodes.rs:element(hr)",
            "",
            "",
            "      column testId=\"@\"\n        hr\n        text \"Separator\"\n",
            "Separator",
        ),
        row(
            "native-range",
            "nodes.rs:control_row(Range); events.rs:on_control",
            "",
            "  state @ = 2\n  action edit@(v: number)\n    @ = v\n",
            "      input type=\"range\" value=@ min=0 max=10 input=edit@ aria-label=\"Amount\"\n      text `${@}` testId=\"@\"\n",
            "2",
        ),
        row(
            "native-switch",
            "nodes.rs:control_row(Switch)",
            "",
            "  state @ = false\n  action edit@(v: bool)\n    @ = v\n",
            "      input type=\"checkbox\" role=\"switch\" checked=@ input=edit@ aria-label=\"Switch\"\n      text `${@}` testId=\"@\"\n",
            "false",
        ),
        row(
            "native-checkbox",
            "nodes.rs:control_row; events.rs:on_control",
            "",
            "  state @ = false\n  action edit@(v: bool)\n    @ = v\n",
            "      input type=\"checkbox\" checked=@ input=edit@ aria-label=\"Check\"\n      text `${@}` testId=\"@\"\n",
            "false",
        ),
        row(
            "native-select",
            "nodes.rs:controlled; props.rs:Value",
            "",
            "  state @ = \"b\"\n  action edit@(v: string)\n    @ = v\n",
            "      select value=@ change=edit@ aria-label=\"Choice\"\n        option \"Alpha\" value=\"a\"\n        option \"Beta\" value=\"b\"\n      text @ testId=\"@\"\n",
            "b",
        ),
        row("controlled-input", "events.rs:runtime_for(input); nodes.rs:runtime", "", "  state @ = \"Draft\"\n  action edit@(v: string)\n    @ = v\n", "      input value=@ input=edit@ aria-label=\"Draft\"\n      text @ testId=\"@\"\n", "Draft"),
        row("keyed-list", "bindings.rs:selection(retained); resource.rs:each", "", "  state @ = [\"One\", \"Two\"]\n  action more@\n    @ = @.concat([\"Three\"])\n", "      column testId=\"@\"\n        for item in @ key=item\n          text item\n      input submit=more@ aria-label=\"Append\"\n", "OneTwo"),
        row("indexed-list", "expr.rs:indexed; routes.rs:instances", "", "  state @ = [\"One\", \"Two\"]\n  action more@\n    @ = @.concat([\"Three\"])\n", "      column testId=\"@\"\n        for item, i in @ key=i\n          text `${i}:${item}`\n      input submit=more@ aria-label=\"Append\"\n", "0:One1:Two"),
        row("conditional-region", "resource.rs:children(If); bindings.rs:hidden", "", "  state @ = true\n  action flip@\n    @ = not @\n", "      if @\n        text \"Shown\" testId=\"@\"\n      input submit=flip@ aria-label=\"Flip\"\n", "Shown"),
        row("match-region", "resource.rs:children(Match)", "", "  state @ = some(\"Some\")\n  action clear@\n    @ = none\n", "      match @\n        case some(v)\n          text v testId=\"@\"\n        case none\n          text \"None\" testId=\"@\"\n      input submit=clear@ aria-label=\"Clear\"\n", "Some"),
        row("dynamic-property", "props.rs:runtime; nodes.rs:runtime", "", "  state @ = false\n  action flip@\n    @ = not @\n", "      button disabled=@ press=flip@\n        text \"Property\" testId=\"@\"\n", "Property"),
        row("finite-style", "styles.rs:declaration; expr.rs:style", "", "  state @ = false\n  action flip@\n    @ = not @\n", "      text \"Style\" color=(@ ? \"red\" : \"blue\") testId=\"@\"\n      button press=flip@\n        text \"Flip\"\n", "Style"),
        row("head", "head.rs:wire", "", "  state @ = \"Title\"\n  action edit@\n    @ = \"Changed\"\n", "      head title=@\n      text @ testId=\"@\"\n      input submit=edit@ aria-label=\"Title\"\n", "Title"),
        row("source-request", "sources.rs:request_helpers; sources.rs:request(pointer,headers,body)", "source get@(n: number) as shape string[]\n  url \"https://matrix.example/rows/{n}\"\n  method \"POST\"\n  header \"X-Mode\" \"matrix\"\n  body json\n  pointer \"/rows\"\n", "  resource @ = get@(1) when false as shape string[] else empty()\n", "      text @.join(\",\") testId=\"@\"\n", ""),
        row("scalar-state", "active.rs:Active::script", "", "  state @ = 0\n  action edit@\n    @ = @ + 1\n", "      text `${@}` testId=\"@\"\n      button press=edit@\n        text \"Increment\"\n", "0"),
        row("svg", "nodes.rs:runtime(namespace)", "", "", "      svg viewBox=\"0 0 10 10\"\n        text \"Vector\" testId=\"@\"\n", "Vector"),
        row("markup", "markup.rs:content", "", "", "      text \"Markup\" markup=\"markdown\" testId=\"@\"\n", "Markup"),
    ];
    rows.push(row(
        "event-submit",
        "events.rs:runtime_for(Form)",
        "",
        "  state @ = 0\n  action edit@\n    @ = @ + 1\n",
        "      input submit=edit@ aria-label=\"Submit\"\n      text `${@}` testId=\"@\"\n",
        "0",
    ));
    for r in rows
        .iter_mut()
        .filter(|r| ["dynamic-property", "finite-style"].contains(&r.name))
    {
        r.declarations
            .push_str("  mutation transaction@ as shape string\n");
    }
    for (name, mode) in [
        ("mutation-newest", ""),
        ("mutation-queue", "queue"),
        ("mutation-parallel", "parallel"),
    ] {
        rows.push(row(name,"resource.rs:transactional; mutation.rs:script", "source get@() as shape string\n  url \"https://matrix.example/save\"\n", &format!("  mutation @ as shape string {mode}\n  action save@\n    send @ = get@()\n"), "      text (match @ { case some(v) => v, case none => \"None\" }) testId=\"@\"\n      button press=save@\n        text \"Save\"\n", "None"));
    }
    for (name, action) in [("timer-once", "after"), ("timer-repeat", "every")] {
        rows.push(row(name,"clock.rs:enabled; clock.rs:interval", "", &format!("  state @ = 0\n  action edit@\n    @ = @ + 1\n  task clock@ when false\n    {action}(100000, edit@)\n"), "      text `${@}` testId=\"@\"\n", "0"));
    }
    for (name, event) in [
        ("event-key", "key"),
        ("event-keyup", "keyup"),
        ("event-capture", "keycapture"),
        ("event-change", "change"),
    ] {
        rows.push(row(
            name,
            "events.rs:disposition; events.rs:runtime_for",
            "",
            "  state @ = \"Event\"\n  action edit@(v: string)\n    @ = v\n",
            &format!("      input {event}=edit@ aria-label=\"Event\"\n      text @ testId=\"@\"\n"),
            "Event",
        ));
    }
    for (name, event) in [
        ("event-focus", "focus"),
        ("event-blur", "blur"),
        ("event-focusin", "focusin"),
        ("event-focusout", "focusout"),
    ] {
        rows.push(row(name,"events.rs:disposition; events.rs:runtime_for", "", "  state @ = 0\n  action edit@\n    @ = @ + 1\n", &format!("      input {event}=edit@ aria-label=\"Event\"\n      text `${{@}}` testId=\"@\"\n"), "0"));
    }
    rows.push(row(
        "event-multiple",
        "events.rs:multiple",
        "",
        "  state @ = 0\n  action edit@\n    @ = @ + 1\n",
        "      button press=edit@ focus=edit@\n        text `${@}` testId=\"@\"\n",
        "0",
    ));
    rows.push(row("event-scroll","events.rs:runtime_for(Frame)", "", "  mutation transaction@ as shape string\n  state @ = 0\n  action edit@(x: number, y: number)\n    @ = y\n", "      scroll scroll=edit@ height=100\n        box height=500\n      text `${@}` testId=\"@\"\n", "0"));
    rows.push(row("paged-append","events.rs:reach; reach.rs:enabled", "", "  state @ = [\"One\"]\n  action more@\n    if @.length == 1\n      @ = @.concat([\"Two\"])\n", "      list virtualized=true estimated-item-height=40 reachend=more@ height=100 overflow-y=\"auto\"\n        for item in @ key=item\n          text item height=40\n      text @.join(\",\") testId=\"@\"\n", "One,Two"));
    for name in [
        "routes",
        "tabs",
        "navigation-listener",
        "region-loader",
        "owned-state",
        "owned-delayed-state",
    ] {
        let mut r = row(
            name,
            "routes.rs:enabled/expanded; regions.rs:eligible; routes.rs:instances",
            "",
            "",
            "      text top(nav).name testId=\"@\"\n",
            "home",
        );
        if name == "navigation-listener" {
            r.declarations =
                "  action navigate@(location: string)\n    nav = open(nav, location)\n".into();
        }
        if name == "region-loader" {
            r.declarations = "  state n@ = 0\n  action edit@\n    n@ = n@ + 1\n".into();
            r.view.push_str("      button press=edit@\n        text `${n@}`\n      link href=\"/away\"\n        text \"Away\"\n");
        }
        if name.starts_with("owned-") {
            r.view.push_str("      for t in nav.tabs key=t.name\n        for e in t.stack key=e.id\n          column navigationKey=`${e.id}`\n            Owned@(active=e.id == top(nav).id)\n");
            let initial = if name == "owned-delayed-state" {
                "range(2)"
            } else {
                "[\"Draft\"]"
            };
            r.post=format!("component Owned@\n  props\n    active: bool\n  state draft = {initial}\n  action edit\n    draft = draft.concat(draft)\n  view\n    column\n      text draft.join(\",\")\n      button press=edit\n        text \"Edit\"\n");
        }
        rows.push(r);
    }
    rows.push(row("scoped-id", "nodes.rs:runtime(scoped_ids)", "", "  state n@ = 1\n  action edit@\n    n@ = 2\n", "      column testId=\"@\"\n        for v in range(n@) key=v\n          view id=\"scoped@\"\n            text \"Scoped\"\n      input submit=edit@ aria-label=\"Scope\"\n", "Scoped"));
    rows.push(row("symbol-image", "nodes.rs:runtime(data-symbol)", "", "  state n@ = 0\n  action edit@\n    n@ = 1\n", "      image \"symbol:add\" aria-label=\"Add\"\n      text \"Symbol\" testId=\"@\"\n      input submit=edit@ aria-label=\"Symbol\"\n", "Symbol"));
    rows.push(row("nontext-input", "nodes.rs:runtime(selection range)", "", "  mutation transaction@ as shape string\n  state @ = \"Draft\"\n  action edit@(v: string)\n    @ = v\n", "      input type=\"email\" value=@ input=edit@ aria-label=\"Email\"\n      text @ testId=\"@\"\n", "Draft"));
    for (name, token) in [
        ("design-token", "matrix.ink"),
        ("design-mode", "matrix.mode"),
    ] {
        let mut r = row(
            name,
            "styles.rs:declaration; tokens.rs:Design (Forma compiler selection)",
            "",
            "",
            &format!("      text \"Token\" color=\"{token}\" testId=\"@\"\n"),
            "rgb(18, 52, 86)",
        );
        r.read = "color";
        rows.push(r);
    }
    rows.push(row(
        "initializer-input",
        "sources.rs:root_initializers; routes.rs:instances",
        "",
        "  state base@ = \"Base\"\n  state @ = base@ + \"!\"\n  action edit@\n    @ = @ + \"+\"\n",
        "      text @ testId=\"@\"\n      input submit=edit@ aria-label=\"Initial\"\n",
        "Base!",
    ));
    for (name, expression, value) in [
        ("helper-slice", "@.slice(0, 1)", "A"),
        (
            "helper-number",
            "(match parseNumber(@) { case some(v) => v.toString(), case none => \"None\" })",
            "12",
        ),
        ("helper-fixed", "12.toFixed(2)", "12.00"),
        ("helper-sort", "sortBy([2, 1], v => v).join(\",\")", "1,2"),
    ] {
        let initial = if name == "helper-number" { "12" } else { "AB" };
        rows.push(row(name,"expr.rs:HELPERS (selected by call)","",&format!("  state @ = \"{initial}\"\n  action edit@\n    @ = @ + \"X\"\n"),&format!("      text {expression} testId=\"@\"\n      input submit=edit@ aria-label=\"Helper\"\n"),value));
    }
    rows.push(row("helper-time", "expr.rs:HELPERS($time)", "", "  state @ = 0\n  action edit@\n    @ = 3600000\n", "      text formatTime(@, 0, \"short\") testId=\"@\"\n      input submit=edit@ aria-label=\"Time\"\n", "12:00 AM"));
    rows.push(row("rich-source", "sources.rs:extended; sources.rs:decode", "shape Row@\n  flag: bool\n  value: option<string>\nsource get@() as shape Row@[]\n  url \"https://matrix.example/rows\"\n", "  resource @ = get@() when false as shape Row@[] else empty()\n", "      text `${@.length}` testId=\"@\"\n", "0"));
    rows.push(row("timer-key", "clock.rs:wire(keyed gate)", "", "  state @ = 0\n  action edit@\n    @ = @ + 1\n  task clock@ when @ > 10 key=@\n    after(100000, edit@)\n", "      text `${@}` testId=\"@\"\n", "0"));
    rows.push(row("mutation-then", "mutation.rs:script(then); sources.rs:spent(queue)", "source get@() as shape string\n  url \"https://matrix.example/save\"\n", "  state @ = 0\n  mutation saved@ as shape string queue then edit@\n  action edit@\n    @ = @ + 1\n  action save@\n    send saved@ = get@()\n", "      text `${@}` testId=\"@\"\n      button press=save@\n        text \"Save\"\n", "0"));
    rows.push(row(
        "root-initializer",
        "sources.rs:root_initializers",
        "source get@() as shape string[]\n  url \"https://matrix.example/rows\"\n",
        "  resource rows@ = get@() when false as shape string[] else empty()\n",
        "      Summary@(seed=(rows@).length.toString())\n",
        "0",
    ));
    let last = rows.last_mut().unwrap();
    last.post="component Summary@\n  props\n    seed: string\n  state snapshot = seed\n  view\n    text snapshot testId=\"@\"\n".into();
    rows.push(row("image-source", "nodes.rs:runtime(image_values); props.rs:image_runtime", "", "  state @ = \"https://matrix.example/a.svg\"\n  action edit@\n    @ = \"https://matrix.example/b.svg\"\n", "      image @ aria-label=\"Image\"\n      text \"Image\" testId=\"@\"\n      input submit=edit@ aria-label=\"Image\"\n", "Image"));
    rows.push(row("routed-href", "routes.rs:navigation_helpers; routes.rs:fragment_href", "", "  state @ = \"/away#target\"\n  action edit@\n    @ = \"/#target\"\n", "      link href=@\n        text \"Fragment\" testId=\"@\"\n      button press=edit@\n        text \"Change\"\n", "Fragment"));
    rows.push(row(
        "url-input",
        "url_inputs.rs:needed; routes.rs:varies",
        "",
        "",
        "      text searchParam(top(nav), \"q\") testId=\"@\"\n",
        "",
    ));
    rows.push(row("mutation-refresh", "mutation.rs:script(refreshes)", "source read@() as shape string[]\n  url \"https://matrix.example/rows\"\nsource write@() as shape string\n  url \"https://matrix.example/save\"\n", "  resource rows@ = read@() when false as shape string[] else empty()\n  mutation @ as shape string refreshes rows@\n  action save@\n    send @ = write@()\n", "      text (match @ { case some(v) => v, case none => \"None\" }) testId=\"@\"\n      button press=save@\n        text \"Save\"\n", "None"));
    rows.push(row(
        "viewport",
        "sources.rs:platform; sources.rs:platform_row",
        "shape Window@\n  width: number\n",
        "  resource @ = exactViewport() as shape Window@\n",
        "      text (@.width >= 1 ? \"Viewport\" : \"Empty\") testId=\"@\"\n",
        "Viewport",
    ));
    rows.push(row(
        "field-derive",
        "derive.rs:dependencies; bindings.rs:inputs",
        "shape Box@\n  value: number\n  other: number\n",
        "  state box@ = Box@(value=1, other=9)\n  derive @ = box@.value\n  action edit@\n    box@ = Box@(value=box@.value, other=10)\n",
        "      text `${@}` testId=\"@\"\n      input submit=edit@ aria-label=\"Field\"\n",
        "1",
    ));
    rows.push(row(
        "parsed-row-number",
        "expr.rs:call(ParseNumber); number_rows.rs:wire",
        "shape Number@\n  price: string\n",
        "  state @ = [Number@(price=\"12\")]\n  action edit@\n    @ = [Number@(price=\"24\")]\n",
        "      column testId=\"@\"\n        for item in @ key=item.price\n          text (match parseNumber(item.price) { case some(n) => n.toString(), case none => \"None\" })\n      input submit=edit@ aria-label=\"Row number\"\n",
        "12",
    ));
    rows.push(row(
        "scalar-leaf",
        "leaf_updates.rs:slots; leaf_updates.rs:wire",
        "",
        "  mutation transaction@ as shape string\n  state @ = \"Draft\"\n  state rows@ = [\"One\", \"Two\"]\n  action edit@(value: string)\n    @ = value\n",
        "      column testId=\"@\"\n        for item in rows@ key=item\n          text @\n      input value=@ input=edit@ aria-label=\"Leaf\"\n",
        "DraftDraft",
    ));
    rows.push(row(
        "root-height",
        "styles.rs:ROOT_HEIGHT_ROWS; output.rs:document",
        "",
        "",
        "      text \"Root\" testId=\"@\"\n",
        "Root",
    ));
    rows.push(row("native-select-press", "nodes.rs:declared control click; resource.rs:event", "", "  state value@ = \"b\"\n  state @ = 0\n  action activate@\n    @ = @ + 1\n", "      select value=value@ press=activate@ aria-label=\"Control\"\n        option \"Alpha\" value=\"a\"\n        option \"Beta\" value=\"b\"\n      text `${@}` testId=\"@\"\n", "0"));

    rows
}
fn source(rows: &[Mechanism], ids: &[usize]) -> String {
    let mut result = String::new();
    let height = if ids.iter().any(|i| rows[*i].name == "root-height") {
        " height=\"100%\""
    } else {
        ""
    };
    let routed = ids.iter().any(|i| {
        [
            "routes",
            "tabs",
            "navigation-listener",
            "region-loader",
            "owned-state",
            "owned-delayed-state",
            "routed-href",
            "url-input",
        ]
        .contains(&rows[*i].name)
    });
    if routed {
        let tabs = ids
            .iter()
            .any(|i| ["tabs", "owned-state", "owned-delayed-state"].contains(&rows[*i].name));
        result.push_str(if tabs {"routes nav\n  tab home \"/\" render=build\n    detail \"/detail\" render=build\n  tab away \"/away\" render=build\n  notfound render=build\n"} else {"routes nav\n  home \"/\" render=build\n    away \"/away\" render=build\n    item \"/items/:id\"\n  notfound render=build\n"});
    }
    if routed && ids.iter().any(|i| rows[*i].name == "region-loader") {
        result = result.replacen("home \"/\" render=build", "home \"/\"", 1);
    }
    for &i in ids {
        result.push_str(&rows[i].pre.replace('@', &format!("m{i}")));
    }
    result.push_str("component App\n");
    for &i in ids {
        result.push_str(&rows[i].declarations.replace('@', &format!("m{i}")));
    }
    if routed {
        if let Some(i) = ids.iter().find(|i| rows[**i].name == "navigation-listener") {
            result.push_str(&format!(
                "  view\n    main navigationKey=`${{top(nav).id}}` navigate=navigatem{i}{height}\n"
            ));
        } else {
            result.push_str(&format!("  view\n    main{height}\n"));
        }
        result.push_str("      link href=\"/away\"\n        text \"Away\"\n");
    } else {
        result.push_str(&format!("  view\n    column{height}\n"));
    }
    for &i in ids {
        result.push_str(&rows[i].view.replace('@', &format!("m{i}")));
    }
    for &i in ids {
        result.push_str(&rows[i].post.replace('@', &format!("m{i}")));
    }
    result
}
fn cases(n: usize) -> Vec<Vec<usize>> {
    (0..n)
        .map(|i| vec![i])
        .chain((0..n).flat_map(|i| (i + 1..n).map(move |j| vec![i, j])))
        .collect()
}
fn publish(rows: &[Mechanism], ids: &[usize], app: &Path, out: &Path) -> exact_op::Envelope {
    fs::create_dir_all(app).unwrap();
    fs::write(
        app.join("app.json"),
        r#"{"name":"Mechanism matrix","app":{"id":"dev.exact.matrix","name":"Mechanism matrix"}}"#,
    )
    .unwrap();
    fs::write(app.join("app.contract"), source(rows, ids)).unwrap();
    let design = app.join("app.forma");
    if ids.iter().any(|i| rows[*i].name.starts_with("design-")) {
        fs::write(&design,"forma matrix\n\naxes\n  mode = normal | compact\n\ntheme\n  matrix.ink = #123456 scheme=fixed\n  matrix.mode = #123456 scheme=fixed\n    when mode=compact: #654321\n").unwrap();
    } else if design.exists() {
        fs::remove_file(design).unwrap();
    }
    exact_static_web::build(&exact_static_web::Build {
        app: app.into(),
        out: out.into(),
        development: false,
        fragment: None,
    })
}
// These four generated shapes cross the same declared unsupported boundary.
const UNSUPPORTED: &[&str] = &[
    "resource+region-loader",
    "keyed-resource+routes",
    "keyed-resource+navigation-listener",
    "keyed-resource+region-loader",
    "resource+routed-href",
    "keyed-resource+routed-href",
    "keyed-resource+url-input",
];
const REFUSAL: &str = "Unsupported pair: resource refresh + scalar routes. Scalar routed refresh needs transactional action lowering";
fn qualifies(name: &str, exit: i32, findings: &[exact_diag::Diagnostic]) -> bool {
    if UNSUPPORTED.contains(&name) {
        exit == 1 && findings.len() == 1 && findings[0].message == REFUSAL
    } else {
        exit == 0 && findings.is_empty()
    }
}
#[test]
fn every_mechanism_and_pair_publishes() {
    let start = Instant::now();
    let rows = mechanisms();
    assert_eq!(rows.len(), 73);
    let inputs = cases(rows.len());
    let temp = tempfile::tempdir().unwrap();
    let mut results = vec![];
    let mut failures = vec![];
    let mut accepted = 0;
    let output = std::env::var_os("EXACT_MATRIX_OUTPUT").map(std::path::PathBuf::from);
    for ids in &inputs {
        let name = ids
            .iter()
            .map(|i| rows[*i].name)
            .collect::<Vec<_>>()
            .join("+");
        let app = temp.path().join("app");
        let out = temp.path().join("site");
        if out.exists() {
            fs::remove_dir_all(&out).unwrap();
        }
        let result = publish(&rows, ids, &app, &out);
        if qualifies(&name, result.exit_code, &result.findings)
            && !UNSUPPORTED.contains(&name.as_str())
        {
            accepted += 1;
            if let Some(dest) = &output {
                fs::create_dir_all(dest).unwrap();
                let dest = dest.join(&name);
                if dest.exists() {
                    fs::remove_dir_all(&dest).unwrap();
                }
                fs::rename(&out, &dest).unwrap();
            }
        } else if !qualifies(&name, result.exit_code, &result.findings) {
            failures.push(format!("{name}: {:?}", result.findings));
        }
        results.push(json!({"name":name,"ids":ids,"accepted":result.exit_code==0&&result.findings.is_empty(),"unsupported":UNSUPPORTED.contains(&name.as_str())&&qualifies(&name,result.exit_code,&result.findings),"findings":result.findings}));
    }
    let receipt = json!({"mechanisms":rows.iter().enumerate().map(|(i,r)|json!({"id":format!("m{i}"),"name":r.name,"selection":r.selection,"value":r.value,"read":r.read})).collect::<Vec<_>>(),"pairs":rows.len()*(rows.len()-1)/2,"accepted":accepted,"wall_ms":start.elapsed().as_millis(),"cases":results});
    println!(
        "MATRIX mechanisms={} pairs={} accepted={accepted}/{} wall_ms={}",
        rows.len(),
        rows.len() * (rows.len() - 1) / 2,
        inputs.len(),
        start.elapsed().as_millis()
    );
    if let Some(dest) = &output {
        fs::write(
            dest.join("matrix.json"),
            serde_json::to_vec_pretty(&receipt).unwrap(),
        )
        .unwrap();
    }
    assert_eq!(
        accepted + UNSUPPORTED.len(),
        inputs.len(),
        "{}",
        failures.join("\n")
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
#[test]
fn seeded_matrix_refuses_a_missing_half_and_internal_seam_failure() {
    let rows = mechanisms();
    let inputs = cases(rows.len());
    assert_eq!(inputs.len(), rows.len() + rows.len() * (rows.len() - 1) / 2);
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("app");
    let ids = [2, 3];
    let result = publish(&rows, &ids, &app, &temp.path().join("site"));
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let html = fs::read_to_string(temp.path().join("site/index.html")).unwrap();
    let accepts = |s: &str| {
        ids.iter()
            .all(|i| s.contains(&format!("data-testid=\"m{i}\"")))
    };
    assert!(accepts(&html));
    assert!(!accepts(&html.replace("data-testid=\"m3\"", "")));
    let mut findings = vec![
        exact_static_web::usage("event attachment needs exactly one hook")
            .findings
            .remove(0),
    ];
    assert!(!qualifies("modal-command+numeric-derive", 1, &findings));
    assert!(!qualifies(UNSUPPORTED[0], 1, &findings));
    findings[0].message = REFUSAL.into();
    assert!(qualifies(UNSUPPORTED[0], 1, &findings));
    assert!(
        !qualifies(UNSUPPORTED[0], 0, &[]),
        "an awaited pair cannot silently start passing"
    );
    assert!(!qualifies("modal-command+numeric-derive", 0, &findings));
}
#[test]
fn seeded_matrix_coverage_refuses_a_missing_pair_and_repeated_publication() {
    fn complete(n: usize, inputs: &[Vec<usize>]) -> bool {
        let expected: std::collections::BTreeSet<_> = cases(n).into_iter().collect();
        let actual: std::collections::BTreeSet<_> = inputs.iter().cloned().collect();
        actual == expected && inputs.len() == n * (n + 1) / 2
    }
    for n in [8, 64] {
        let start = Instant::now();
        let inputs = cases(n);
        assert!(complete(n, &inputs));
        assert_eq!(inputs.iter().filter(|ids| ids.len() == 1).count(), n);
        assert_eq!(
            inputs.iter().filter(|ids| ids.len() == 2).count(),
            n * (n - 1) / 2
        );
        let mut missing = inputs.clone();
        missing.pop();
        assert!(!complete(n, &missing));
        let mut repeated = inputs.clone();
        repeated.push(inputs[0].clone());
        assert!(!complete(n, &repeated));
        println!(
            "MATRIX_WORK mechanisms={n} publications={} pairs={} wall_us={}",
            inputs.len(),
            n * (n - 1) / 2,
            start.elapsed().as_micros()
        );
    }
}
#[test]
fn repaired_scalar_visit_handlers_match_the_copied_runner() {
    use exact_runner::{ControlValue as C, Event as E, KeyboardEvent as K};
    let rows = mechanisms();
    let href = rows.iter().position(|r| r.name == "routed-href").unwrap();
    let mut frames = vec![];
    for (name, event, dom) in [
        (
            "controlled-input",
            E::Input(C::Text("Changed".into())),
            "input",
        ),
        ("event-key", E::Key(K::chord("Changed")), "keydown"),
        ("event-keyup", E::Keyup(K::chord("Changed")), "keyup"),
        (
            "event-capture",
            E::Keycapture(K::chord("Changed")),
            "keydown",
        ),
        (
            "event-change",
            E::Change(C::Text("Changed".into())),
            "change",
        ),
    ] {
        let id = rows.iter().position(|r| r.name == name).unwrap();
        let source = source(&rows, &[id, href])
            .lines()
            .map(|line| {
                if line.trim_start().starts_with("input ") {
                    format!("{line} testId=\"control\"\n")
                } else {
                    format!("{line}\n")
                }
            })
            .collect::<String>();
        let mut runner = exact_runner::Runner::boot(
            contract::compile(&source).unwrap(),
            (),
            exact_kernel::Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let key = runner.kernel().find_first_by_test_id("control").unwrap();
        let node = runner.kernel().node_by_key(key).unwrap().id;
        runner.dispatch(node, event).unwrap();
        assert!(runner.take_commands().is_empty());
        let key = runner
            .kernel()
            .find_first_by_test_id(&format!("m{id}"))
            .unwrap();
        let text = runner
            .kernel()
            .node_by_key(key)
            .unwrap()
            .props
            .str(exact_kernel::PropId::Text)
            .unwrap();
        assert_eq!(text, "Changed");
        frames.push(json!({"name":format!("{name}+routed-href"),"id":format!("m{id}"),"event":dom,"value":text}));
    }
    if let Some(output) = std::env::var_os("EXACT_MATRIX_OUTPUT") {
        fs::create_dir_all(&output).unwrap();
        fs::write(
            Path::new(&output).join("handlers.json"),
            serde_json::to_vec(&frames).unwrap(),
        )
        .unwrap();
    }
}
