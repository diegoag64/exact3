#[path = "caltrain-home/home_data.rs"]
mod home_data;
#[path = "caltrain-home/home_parity.rs"]
mod home_parity;
#[path = "../../apps/caltrain/data/src/lib.rs"]
mod timetable;

use exact_kernel::{Kernel, PropId};
use exact_runner::{ControlValue, Event, Runner};
use serde_json::{json, Value};
use std::{fs, path::Path};

const ROOT: &str = env!("CARGO_MANIFEST_DIR");
const BOARDS: [&str; 2] = ["board-north", "board-south"];
type Home = Runner<timetable::Caltrain>;

fn node<D: exact_runner::DataSource>(runner: &Runner<D>, name: &str) -> u32 {
    let kernel = runner.kernel();
    kernel
        .node_by_key(kernel.find_by_test_id(name)[0])
        .unwrap()
        .id
}

fn texts(runner: &Home, name: &str) -> Vec<String> {
    fn visit(kernel: &Kernel, id: u32, out: &mut Vec<String>) {
        let node = kernel.node(id).unwrap();
        if let Some(text) = node.props.str(PropId::Text) {
            if !text.trim().is_empty() {
                out.push(text.into());
            }
        }
        for child in node.children() {
            visit(kernel, child, out);
        }
    }
    let mut out = vec![];
    visit(runner.kernel(), node(runner, name), &mut out);
    out
}

fn trace() -> Value {
    let plan =
        contract::compile_path(&Path::new(ROOT).join("../apps/caltrain/app.contract")).unwrap();
    let mut runner = Runner::boot(
        plan,
        timetable::Caltrain,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let boards = |runner: &Home| BOARDS.map(|name| texts(runner, name));
    let initial = boards(&runner);
    runner.advance(720_000.0).unwrap();
    let on_time = boards(&runner);
    assert_eq!(on_time[1][1], "0");
    runner.advance(721_000.0).unwrap();
    let after = boards(&runner);
    assert!(!after[1].contains(&on_time[1][2]));
    let press = |runner: &mut Home, name| {
        runner.dispatch(node(runner, name), Event::Press).unwrap();
    };
    press(&mut runner, "change-station");
    press(&mut runner, "station-paloalto");
    let selected = boards(&runner);
    press(&mut runner, "change-station");
    runner
        .dispatch(node(&runner, "station-sf"), Event::Hover(true))
        .unwrap();
    let hovered = texts(&runner, "station-hot-sf");
    runner
        .dispatch(node(&runner, "station-sf"), Event::Hover(false))
        .unwrap();
    assert!(!runner.kernel().find_by_test_id("row-sf").is_empty());
    runner
        .dispatch(
            node(&runner, "station-search"),
            Event::Input(ControlValue::Text("sAn".into())),
        )
        .unwrap();
    let search = texts(&runner, "stations-screen");
    json!({"initial": initial, "onTime": on_time, "after": after, "selected": selected, "search": search, "hovered": hovered})
}

fn stage(app: &Path, fixture: &Path) {
    let repo = Path::new(ROOT).parent().unwrap();
    let source = app.join("data/src");
    fs::create_dir_all(&source).unwrap();
    fs::create_dir_all(app.join("assets")).unwrap();
    for file in ["app.contract", "app.json"] {
        fs::copy(fixture.join(file), app.join(file)).unwrap();
    }
    fs::copy(
        repo.join("apps/caltrain/assets/caltrain.png"),
        app.join("assets/caltrain.png"),
    )
    .unwrap();
    home_data::HomeAnswers::read().write_crate_source(&source.join("lib.rs"));
    fs::write(
        app.join("Cargo.toml"),
        format!(
            r#"
[workspace]
[package]
name = "caltrain-home-logic"
version = "0.0.0"
edition = "2021"
[lib]
path = "module.rs"
crate-type = ["cdylib"]
[dependencies]
caltrain-home-data = {{ path = "data" }}
exact-logic-abi = {{ path = {:?} }}
"#,
            repo.join("logic/abi")
        ),
    )
    .unwrap();
    fs::write(
        app.join("data/Cargo.toml"),
        format!(
            r#"
[package]
name = "caltrain-home-data"
version = "0.0.0"
edition = "2021"
[dependencies]
exact-runner = {{ path = {:?} }}
"#,
            repo.join("runner")
        ),
    )
    .unwrap();
    fs::write(
        app.join("module.rs"),
        "exact_logic_abi::export!(caltrain_home_data::HomeAnswers, caltrain_home_data::HomeAnswers);\n",
    )
    .unwrap();
}

fn document_failures(files: &[Value], limits: &toml::Table) -> Vec<String> {
    let mut failures = vec![];
    for (path, ceiling) in limits {
        let Some(file) = files.iter().find(|file| file["file"] == *path) else {
            failures.push(format!("{path} is missing"));
            continue;
        };
        for unit in ["raw", "brotli"] {
            let actual = file[unit].as_u64().unwrap();
            let limit = ceiling[unit].as_integer().unwrap() as u64;
            if actual > limit {
                failures.push(format!("{path} {unit}: {actual} exceeds {limit} B"));
            }
        }
    }
    for file in files {
        let path = file["file"].as_str().unwrap();
        if path.ends_with(".html") && !limits.contains_key(path) {
            failures.push(format!("{path} has no ceiling"));
        }
    }
    failures
}

#[test]
#[ignore = "requires exact-web-bake and EXACT_CALTRAIN_SITE for the browser publication"]
fn home_publication_and_runner_trace() {
    let fixture = Path::new(ROOT).join("tests/caltrain-home");
    let work = std::path::PathBuf::from(std::env::var_os("EXACT_CALTRAIN_SITE").unwrap());
    fs::create_dir_all(&work).unwrap();
    let app = work.join("app");
    stage(&app, &fixture);
    fs::write(
        work.join("runner.json"),
        serde_json::to_vec(&trace()).unwrap(),
    )
    .unwrap();
    let limits: toml::Table = toml::from_str(include_str!("caltrain-home/bytes.toml")).unwrap();
    let mut failures = vec![];
    for (mode, development) in [("release", false), ("development", true)] {
        let result = exact_static_web::build(&exact_static_web::Build {
            app: app.clone(),
            out: work.join(mode),
            development,
            fragment: None,
        });
        if result.exit_code != 0 {
            failures.push(format!("{mode}: {:?}", result.findings));
            continue;
        }
        let files = result.result["files"].as_array().unwrap();
        println!("{mode}: {}", result.result["files"]);
        failures.extend(
            document_failures(files, limits[mode].as_table().unwrap())
                .into_iter()
                .map(|finding| format!("{mode}: {finding}")),
        );
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn home_document_ceiling_refuses_one_byte_of_growth() {
    let limits: toml::Table = toml::from_str("[\"index.html\"]\nraw = 8\nbrotli = 4").unwrap();
    for (raw, brotli, expected) in [
        (8, 4, vec![]),
        (7, 3, vec![]),
        (
            9,
            5,
            vec![
                "index.html raw: 9 exceeds 8 B",
                "index.html brotli: 5 exceeds 4 B",
            ],
        ),
    ] {
        assert_eq!(
            document_failures(
                &[json!({"file": "index.html", "raw": raw, "brotli": brotli})],
                &limits
            ),
            expected
        );
    }
}

fn sample_publications(name: &str, source: impl Fn(usize) -> String) {
    let work = std::path::PathBuf::from(std::env::var_os("EXACT_CALTRAIN_SITE").unwrap());
    let app = work.join(format!("{name}-app"));
    fs::create_dir_all(&app).unwrap();
    fs::write(
        app.join("app.json"),
        r#"{"name":"Sample","app":{"id":"org.exact.sample","name":"Sample","origin":"https://sample.example"}}"#,
    )
    .unwrap();
    let mut failures = vec![];
    for rows in [8, 64] {
        fs::write(app.join("app.contract"), source(rows)).unwrap();
        for (mode, development) in [("release", false), ("development", true)] {
            let result = exact_static_web::build(&exact_static_web::Build {
                app: app.clone(),
                out: work.join(format!("{name}-{mode}-{rows}")),
                development,
                fragment: None,
            });
            if result.exit_code != 0 {
                failures.push(format!("{mode}/{rows}: {:?}", result.findings));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
#[ignore = "publishes clock sample documents for the browser cost check"]
fn timer_clock_sample_publications() {
    sample_publications("clock", |rows| {
        format!(
            r#"component App
  state elapsed = 0
  state delta = 0
  action tick
    elapsed = performanceNow()
    delta = performanceNow() - performanceNow()
  task ticker mount
    every(1000, tick)
  view
    column
      text elapsed.toString() testId="elapsed"
      text delta.toString() testId="delta"
      for i in range({rows}) key=i
        text "Retained" testId="retained"
"#
        )
    });
}

#[test]
#[ignore = "publishes scheme sample documents for browser transaction and cost checks"]
fn scheme_sample_publications() {
    let sample = |rows, viewport: bool| {
        let shape = if viewport {
            "shape Window\n  width: number\n"
        } else {
            ""
        };
        let resource = if viewport {
            "  resource viewport = exactViewport() as shape Window\n"
        } else {
            ""
        };
        let view = if viewport {
            "      text viewport.width.toString() testId=\"width\"\n"
        } else {
            ""
        };
        format!(
            r#"{shape}component App
{resource}  state result = 0
  state divisor = 0
  action refuse
    setScheme("dark")
    result = 1 / divisor
  action dark
    setScheme("dark")
  action system
    setScheme("system")
  view
    column
{view}      text result.toString() testId="result"
      button press=refuse testId="refuse"
        text "Refuse"
      button press=dark testId="dark"
        text "Dark"
      button press=system testId="system"
        text "System"
      for i in range({rows}) key=i
        text "Retained" testId="retained"
"#
        )
    };
    sample_publications("scheme", |rows| sample(rows, false));
    sample_publications("scheme-viewport", |rows| sample(rows, true));
}

#[test]
#[ignore = "publishes hover sample documents for browser delivery and cost checks"]
fn hover_sample_publications() {
    let source = include_str!("caltrain-home/hover.contract");
    let anchor = "range(8)";
    assert_eq!(source.matches(anchor).count(), 1);
    sample_publications("hover", |rows| {
        source.replacen(anchor, &format!("range({rows})"), 1)
    });
}

#[test]
#[ignore = "publishes attachment sample documents for the retirement cost check"]
fn attachment_sample_publications() {
    sample_publications("attachment", |rows| {
        format!(
            r#"component App
  state shown = true
  state amount = 0
  state divisor = 0
  state last = ""
  state hovered = false
  action retire
    shown = false
  action refuse
    shown = false
    amount = 1 / divisor
  action key(value: string)
    last = value
  action hover(over: bool)
    hovered = over
  view
    column
      head description="Attachment sample"
      text "/*control.after-patch*/" testId="literal"
      text last testId="last"
      text hovered.toString() testId="hovered"
      text amount.toString()
      button press=retire testId="retire"
        text "Retire"
      button press=refuse testId="refuse"
        text "Refuse"
      if shown
        column testId="retiring"
          input key=key aria-label="Key log input" testId="key"
          button hover=hover testId="hover"
            text "Hover"
      for i in range({rows}) key=i
        text "Retained" testId="retained"
"#
        )
    });
}

fn root_color_sample(rows: usize, initial: &str, new_payload: &str) -> String {
    format!(
        r#"component App
  state sky = {initial}
  state count = 0
  derive canvasColor = match sky {{ case some(c) => c, case none => "-exact-grouped-background" }}
  action toggle
    sky = match sky {{ case some(c) => none, case none => some({new_payload}) }}
  action tick
    count = count + 1
  task ticker mount
    every(60000, tick)
  view
    main background-color=canvasColor testId="root-color"
      button press=toggle testId="toggle"
        text "Toggle"
      button press=tick testId="tick"
        text count.toString()
      for i in range({rows}) key=i
        text "Retained" testId="retained"
"#
    )
}

#[test]
#[ignore = "publishes enabled and disabled root backgrounds for the browser check"]
fn root_color_sample_publications() {
    sample_publications("style", |rows| {
        root_color_sample(rows, r##"some("#05081a")"##, r##""#05081a""##)
    });
    sample_publications("style-plain", |rows| {
        root_color_sample(rows, "none", r##""#05081a""##)
    });
}

#[test]
fn root_color_refuses_a_second_payload_in_the_same_slot() {
    let work = tempfile::tempdir().unwrap();
    let app = work.path();
    fs::write(
        app.join("app.json"),
        r#"{"name":"Sample","app":{"id":"org.exact.sample","name":"Sample","origin":"https://sample.example"}}"#,
    ).unwrap();
    fs::write(
        app.join("app.contract"),
        root_color_sample(8, r##"some("#05081a")"##, r##""#881101""##),
    )
    .unwrap();
    let result = exact_static_web::build(&exact_static_web::Build {
        app: app.into(),
        out: app.join("site"),
        development: false,
        fragment: None,
    });
    assert_ne!(
        result.exit_code, 0,
        "the limited proof must refuse independently written payloads"
    );
    assert!(
        result.findings.iter().any(|finding| finding
            .message
            .contains("value needs finite constant alternatives")),
        "{:?}",
        result.findings
    );
    assert!(!app.join("site").exists());
}

#[test]
#[ignore = "publishes both timer actions across a deferred route navigation"]
fn clock_route_sample_publications() {
    sample_publications("clock-route", |rows| {
        format!(
            r#"routes nav
  home "/" render=build
    detail "/detail" render=request
  notfound render=build
component App
  state elapsed = 0
  action tick
    elapsed = performanceNow()
  task ticker mount
    every(1000, tick)
  view
    main
      if top(nav).name == "home"
        link href="/detail" testId="link"
          text "Detail"
      else
        text "Detail page" testId="detail"
      text elapsed.toString() testId="elapsed"
      for i in range({rows}) key=i
        text "Retained" testId="retained"
"#
        )
    });
}

#[test]
#[ignore = "publishes a routed viewport with an authored title for the browser check"]
fn authored_metadata_attachment_publication() {
    let work = std::path::PathBuf::from(std::env::var_os("EXACT_CALTRAIN_SITE").unwrap());
    let app = work.join("metadata-app");
    fs::create_dir_all(&app).unwrap();
    fs::write(
        app.join("app.json"),
        r#"{"name":"function routeGates(){for(const [index,row]of resources.entries()){","app":{"id":"org.exact.metadata","name":"Metadata"}}"#,
    )
    .unwrap();
    fs::write(
        app.join("app.contract"),
        include_str!("root-head.contract").replacen(
            "component App\n",
            "shape Window\n  width: number\ncomponent App\n  resource viewport = exactViewport() as shape Window\n",
            1,
        ).replacen(
            "text \"Change\"",
            "text viewport.width.toString()",
            1,
        ),
    )
    .unwrap();
    for (mode, development) in [("release", false), ("development", true)] {
        let result = exact_static_web::build(&exact_static_web::Build {
            app: app.clone(),
            out: work.join(format!("metadata-{mode}")),
            development,
            fragment: None,
        });
        assert_eq!(result.exit_code, 0, "{mode}: {:?}", result.findings);
    }
}

#[test]
#[ignore = "publishes scheme effects with a timer and a resource"]
fn scheme_late_refusal_publications() {
    sample_publications("scheme-late", |rows| {
        format!(
            r#"shape Reply
  value: string
source sample() as shape Reply[]
  url "https://sample.example/value"
component App
  state timing = false
  state requesting = false
  state beats = 0
  state focused = 0
  resource reply = sample() when requesting as shape Reply[] else empty()
  action startTimer
    setScheme("dark")
    timing = true
  action startDialog
    setScheme("dark")
    timing = true
    showModal("scheme-dialog")
  action focusDialog
    focused = focused + 1
  action startRequest
    setScheme("dark")
    requesting = true
  action tick
    beats = beats + 1
  task ticker when timing
    after(30, tick)
  view
    column
      button press=startTimer testId="timer"
        text "Start timer"
      button press=startRequest testId="request"
        text "Start request"
      button press=startDialog testId="open-dialog"
        text "Open dialog"
      dialog id="scheme-dialog"
        input focus=focusDialog autofocus=true aria-label="Dialog input" testId="dialog-input"
      text focused.toString() testId="focused"
      text beats.toString() testId="beats"
      text reply.length.toString() testId="reply"
      for i in range({rows}) key=i
        text "Retained" testId="retained"
"#
        )
    });
}

#[test]
#[ignore = "publishes a scheme action and a sibling route under an app path"]
fn scheme_scope_publications() {
    sample_publications("scheme-scope", |_| {
        r#"routes nav
  home "/app" render=build
    detail "/app/detail" render=request
  notfound render=build
component App
  action follow(url: string)
    nav = go(nav, url)
  action dark
    setScheme("dark")
  view
    main navigate=follow navigationKey=`${top(nav).id}`
      if top(nav).name == "home"
        button press=dark testId="dark"
          text "Dark"
        link href="/app/detail" testId="detail"
          text "Detail"
      else
        text "Detail page"
"#
        .into()
    });
    sample_publications("scheme-only", |_| {
        r#"component App
  action dark
    setScheme("dark")
  action system
    setScheme("system")
  view
    main
      button press=dark testId="dark"
        text "Dark"
      button press=system testId="system"
        text "System"
"#
        .into()
    });
}

#[test]
#[ignore = "publishes removable single-handler inputs with and without hover"]
fn retired_input_publications() {
    let source = |rows, hover| {
        format!(
            r#"component App
  state showing = true
  state query = ""
  action removeRow
    showing = false
  action inputText(value: string)
    query = value
  action ignore(over: bool)
    query = query
  action tick
    query = query
  task timer when showing == false
    after(1000, tick)
  view
    main
{hover}      button press=removeRow testId="remove"
        text "Remove"
      text query testId="query"
      if showing
        input value=query input=inputText aria-label="Search" testId="input"
      column testId="text-root" gap=(showing ? 1 : 2)
        input value=query input=inputText aria-label="Search two" testId="text-input"
      for i in range({rows}) key=i
        text "Retained" testId="retained"
"#
        )
    };
    sample_publications("retired-input", |rows| {
        source(
            rows,
            "      button hover=ignore testId=\"hover\"\n        text \"Hover\"\n",
        )
    });
    sample_publications("contained-input", |rows| source(rows, ""));
    sample_publications("retired-shape", |rows| {
        format!(
            r#"component App
  state showing = true
  state count = ""
  state hovered = false
  action retire
    showing = false
  action press(by: string)
    count = count + by
  action hover(over: bool)
    hovered = over
  view
    main
      button hover=hover testId="hover"
        text "Hover"
      button press=retire testId="remove"
        text "Remove"
      text count testId="count"
      text hovered.toString() testId="hovered"
      if showing
        column
          button press=press("A") testId="shaped-first"
            text count
        column
          button press=press("B") testId="shaped-second"
            text count
      for i in range({rows}) key=i
        text "Retained" testId="retained"
"#
        )
    });
}

#[test]
#[ignore = "publishes retained hover targets across deferred handoff"]
fn hover_route_publications() {
    let route = |rows| {
        format!(
            r#"routes nav
  home "/" render=build
    detail "/detail" render=request
  notfound render=build
component App
  state showing = true
  state hot = ""
  state count = 0
  state pressed = false
  action follow(url: string)
    nav = go(nav, url)
  action pressSecond
    pressed = true
  action retire
    showing = false
  action restore
    showing = true
  action moved(id: string, over: bool)
    count = count + 1
    hot = over ? id : ""
  view
    main navigate=follow navigationKey=`${{top(nav).id}}`
      button hover=moved("first") testId="first"
        text "First"
      text hot testId="hot"
      text count.toString() testId="count"
      text pressed.toString() testId="pressed"
      if top(nav).name == "home"
        link href="/detail" testId="link"
          text "Detail"
      else
        button press=retire testId="retire"
          text "Remove"
        button press=restore testId="restore"
          text "Restore"
        if showing
          button press=pressSecond hover=moved("second") testId="second"
            text "Second"
      for i in range({rows}) key=i
        text "Retained" testId="retained"
"#
        )
    };
    sample_publications("hover-route", route);
    sample_publications("hover-cold", |rows| {
        let authored = route(rows);
        let hover = r#"button hover=moved("first")"#;
        assert_eq!(authored.matches(hover).count(), 1);
        authored.replacen(hover, "button press=pressSecond", 1)
    });
}

#[test]
#[ignore = "publishes a timer whose route is reached after mount"]
fn detail_clock_publications() {
    sample_publications("clock-detail", |rows| {
        format!(
            r#"routes nav
  home "/" render=build
    detail "/detail" render=request
  notfound render=build
component App
  state elapsed = 0
  state count = 0
  action tick
    elapsed = performanceNow()
  action increment
    count = count + 1
  task ticker when top(nav).name == "detail"
    every(1000, tick)
  view
    main
      if top(nav).name == "home"
        button press=increment testId="count"
          text count.toString()
        link href="/detail" testId="link"
          text "Detail"
      else
        text "Detail page" testId="detail"
      text elapsed.toString() testId="elapsed"
      for i in range({rows}) key=i
        text "Retained" testId="retained"
"#
        )
    });
}

#[test]
fn root_color_refuses_an_option_restored_by_the_browser_visit() {
    check_browser_restored_root_color("c", false);
}

#[test]
fn root_color_publishes_literal_arms_for_an_option_restored_by_the_browser_visit() {
    check_browser_restored_root_color(r#""black""#, true);
}

fn check_browser_restored_root_color(some_arm: &str, publishes: bool) {
    let work = tempfile::tempdir().unwrap();
    fs::write(
        work.path().join("app.json"),
        r#"{"name":"Visit color","app":{"id":"org.exact.visit-color","name":"Visit color"}}"#,
    )
    .unwrap();
    fs::write(
        work.path().join("app.contract"),
        r##"routes nav
  home "/" render=build
    detail "/detail" render=build
  notfound render=build
component App
  state sky = some("#05081a")
  derive canvas = match sky { case some(c) => c, case none => "white" }
  action toggle
    sky = match sky { case some(c) => none, case none => some("#05081a") }
  view
    main background-color=canvas
      text canvas
      button press=toggle
        text "Toggle"
"##
        .replace("=> c,", &format!("=> {some_arm},")),
    )
    .unwrap();
    for development in [false, true] {
        let out = work.path().join(if development {
            "development"
        } else {
            "release"
        });
        let result = exact_static_web::build(&exact_static_web::Build {
            app: work.path().into(),
            out: out.clone(),
            development,
            fragment: None,
        });
        if publishes {
            assert_eq!(result.exit_code, 0, "{:?}", result.findings);
            let html = fs::read_to_string(out.join("index.html")).unwrap();
            assert!(html.contains("style=\"background-color:#000000ff;\""));
            assert!(html.contains("background-color:#ffffffff;"));
            continue;
        }
        assert_ne!(result.exit_code, 0, "browser-restored root color published");
        assert!(
            result.findings.iter().any(|finding| finding
                .message
                .contains("root background option can be restored by a browser visit")),
            "{:?}",
            result.findings
        );
        assert!(!out.exists());
    }
}

#[test]
#[ignore = "publishes authored text that resembles continuation assembly code"]
fn authored_continuation_publications() {
    sample_publications("continuation-text", |_| {
        r#"routes nav
  home "/" render=build
    detail "/detail" render=request
  notfound render=build
component App
  state label = "routeInput(destination,owner); document.currentScript.remove(); adopt(r,view());turn(()=>{});"
  action follow(url: string)
    nav = go(nav, url)
  action dark
    setScheme("dark")
  view
    main navigate=follow navigationKey=`${top(nav).id}`
      text label testId="literal"
      if top(nav).name == "home"
        button press=dark testId="dark"
          text "Dark"
        link href="/detail" testId="link"
          text "Detail"
      else
        text "Detail page" testId="detail"
"#.into()
    });
    sample_publications("instance-key-text", |rows| {
        format!(
            r#"routes nav
  tab home "/" render=build
    detail "/detail" render=request
  tab other "/other" render=build
  notfound render=build
component App
  state label = "Before"
  action follow(url: string)
    nav = go(nav, url)
  action writeLabel
    label = "}})([v,...items]))"
  view
    main navigate=follow navigationKey=`${{top(nav).id}}`
      text "}})([v,...items]))" testId="literal"
      text label testId="written"
      button press=writeLabel testId="write"
        text "Write"
      for i in range({rows}) key=i
        text "Retained" testId="retained"
"#
        )
    });
}

#[test]
#[ignore = "publishes removed focus and hover targets for a browser history traversal"]
fn retired_visit_publications() {
    sample_publications("retired-visit", |rows| {
        format!(
            r#"routes nav
  home "/" render=build
    middle "/middle" render=build
      detail "/detail" render=build
  notfound render=build
component App
  state entered = false
  action follow(url: string)
    nav = go(nav, url)
  action middle
    nav = push(nav, "/middle")
  action detail
    nav = push(nav, "/detail")
  action previous
    nav = back(nav)
  action hover(inside: bool)
    if inside
      entered = true
    else
      nav = back(nav)
  view
    main navigate=follow navigationKey=`${{top(nav).id}}`
      text top(nav).name testId="route"
      if top(nav).name == "home"
        button press=middle testId="middle"
          text "Middle"
      if top(nav).name == "middle"
        button press=detail testId="detail"
          text "Detail"
      if top(nav).name == "detail"
        input blur=previous aria-label="Go back on blur" testId="blur"
        button hover=hover testId="hover"
          text "Go back on leave"
        text entered.toString() testId="entered"
      for i in range({rows}) key=i
        text "Retained" testId="retained"
"#
        )
    });
}
