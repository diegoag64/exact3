use exact_static_web::{build, Build};
use std::path::{Path, PathBuf};

#[test]
#[ignore = "driven by the publication scope check"]
fn app_publications() {
    let output = PathBuf::from(std::env::var_os("EXACT_SCRIPT_SCOPE_APPS").unwrap());
    let apps = Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps");
    for (name, path) in [
        ("hello", "hello"),
        ("notes", "notes"),
        ("forma", "forma-starter"),
        ("turn", "web-fixture/turn"),
        ("fixture", "web-fixture"),
        ("routes", "web-fixture/routes"),
    ] {
        for (mode, development) in [("release", false), ("development", true)] {
            let result = build(&Build {
                app: apps.join(path),
                out: output.join(name).join(mode),
                development,
                fragment: None,
            });
            assert_eq!(result.exit_code, 0, "{path}/{mode}: {:?}", result.findings);
        }
    }
}

fn fixture_publication(output: &Path) {
    let result = build(&Build {
        app: Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/web-fixture"),
        out: output.into(),
        development: false,
        fragment: None,
    });
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
}

#[test]
fn cold_routes_omit_unreachable_shop_arms() {
    let output = tempfile::tempdir().unwrap();
    let output = output.path().join("site");
    fixture_publication(&output);
    for (file, main_raw) in [("form/index.html", 20736), ("live/index.html", 20431)] {
        let html = std::fs::read_to_string(output.join(file)).unwrap();
        let script = html.split_once("<script>").unwrap().1;
        for code in [
            "routeHref(",
            "function routeURL(",
            "product-return",
            "cart-badge",
        ] {
            assert!(!script.contains(code), "{file}: emitted {code}");
        }
        assert!(
            html.len() < main_raw,
            "{file}: {} >= {main_raw}",
            html.len()
        );
    }
}

#[test]
fn cold_product_links_select_only_the_plain_helper() {
    let output = tempfile::tempdir().unwrap();
    let output = output.path().join("site");
    fixture_publication(&output);
    for file in ["routes/3.html", "routes/4.html"] {
        let html = std::fs::read_to_string(output.join(file)).unwrap();
        assert_eq!(
            html.matches(include_str!("../src/route-href.js")).count(),
            1,
            "{file}: plain helper"
        );
        assert!(!html.contains("routeHrefBase("), "{file}: fragment wrapper");
        assert_eq!(
            html.matches("function routeURL(").count(),
            1,
            "{file}: URL prelude"
        );
    }
}

fn publish_witness(source: &str, output: &Path, development: bool) {
    std::fs::create_dir_all(output.parent().unwrap()).unwrap();
    let app = tempfile::tempdir().unwrap();
    std::fs::write(
        app.path().join("app.json"),
        include_str!("../../apps/hello/app.json"),
    )
    .unwrap();
    std::fs::write(app.path().join("app.contract"), source).unwrap();
    let result = build(&Build {
        app: app.path().into(),
        out: output.into(),
        development,
        fragment: None,
    });
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
}

const LIVE: &str = r#"routes nav
  home "/"
    about "/about"

component App
  derive dest = "/about"
  action follow(url: string)
    nav = go(nav, url)
  view
    main navigationKey=`${top(nav).id}` navigate=follow
      link href=dest testId="derived-link"
        text "About"
      text top(nav).name testId="route-name"
"#;

const SCALAR: &str = r#"routes nav
  home "/" render=build
    about "/about" render=request

component App
  state count = 0
  derive current = top(nav)
  action follow(url: string)
    nav = go(nav, url)
  action add
    count = count + 1
  view
    main navigationKey=`${top(nav).id}` navigate=follow
      if current.name == "home"
        text "function routeHref(" testId="authored-marker"
        text count.toFixed(1) testId="amount"
        button press=add testId="add"
          text "Add"
        link href="/about" testId="about"
          text "About"
        if current.name == "about" and current.name != "home"
          text "Unreachable" testId="and-dead"
        if current.name == "home" and count == 1
          text "Live state" testId="and-live"
      else
        text "About" testId="route-name"
"#;

#[test]
fn cold_and_prunes_only_route_invariant_guards() {
    let output = tempfile::tempdir().unwrap();
    let site = output.path().join("site");
    publish_witness(SCALAR, &site, false);
    let html = std::fs::read_to_string(site.join("index.html")).unwrap();
    let script = html.split_once("<script>").unwrap().1;
    assert!(!script.contains("and-dead"), "dead name guard emitted");
    assert!(script.contains("and-live"), "state-based guard omitted");
}
#[test]
fn live_derive_of_literal_selects_its_href_helper() {
    let output = tempfile::tempdir().unwrap();
    for development in [false, true] {
        let site = output.path().join(if development {
            "development"
        } else {
            "release"
        });
        publish_witness(LIVE, &site, development);
        let html = std::fs::read_to_string(site.join("index.html")).unwrap();
        assert!(
            html.contains("href:routeHref("),
            "development={development}: dynamic href"
        );
        assert_eq!(
            html.matches("function routeHref(").count(),
            1,
            "development={development}: href helper"
        );
    }
}

#[test]
fn dynamic_fragment_href_selects_the_wrapper() {
    let output = tempfile::tempdir().unwrap();
    let source = LIVE.replacen(
        "derive dest = \"/about\"",
        "derive dest = \"/about#purpose\"",
        1,
    );
    assert_ne!(source, LIVE);
    let site = output.path().join("site");
    publish_witness(&source, &site, false);
    let html = std::fs::read_to_string(site.join("index.html")).unwrap();
    assert_eq!(html.matches("function routeHrefBase(").count(), 1);
    assert_eq!(html.matches("function routeHref(").count(), 1);
}
#[test]
fn scalar_cold_counter_selects_its_fixed_helper() {
    let output = tempfile::tempdir().unwrap();
    let scalar = scalar_source();
    let site = output.path().join("site");
    publish_witness(&scalar, &site, false);
    let html = std::fs::read_to_string(site.join("index.html")).unwrap();
    assert!(
        html.contains("function render(){const v0=String($fixed("),
        "scalar text update"
    );
    assert_eq!(html.matches("const $fixed=").count(), 1, "fixed helper");
}

#[test]
#[ignore = "driven by the Chromium scope witnesses"]
fn helper_publications() {
    let output = PathBuf::from(std::env::var_os("EXACT_SCRIPT_SCOPE_APPS").unwrap());
    let scalar = scalar_source();
    for (mode, development) in [("release", false), ("development", true)] {
        for (name, source) in [
            ("literal-href", LIVE),
            ("scalar-fixed", scalar.as_str()),
            ("route-guards", SCALAR),
            ("stateless-key", PATTERN),
        ] {
            publish_witness(source, &output.join(name).join(mode), development);
        }
    }
}
// A changing structural guard uses the transaction; the scalar counter stands alone.
fn scalar_source() -> String {
    let state_guard = "        if current.name == \"home\" and count == 1\n          text \"Live state\" testId=\"and-live\"\n";
    assert_eq!(SCALAR.matches(state_guard).count(), 1);
    SCALAR.replace(state_guard, "")
}

const PATTERN: &str = r#"routes nav
  home "/" render=build
    item "/items/:id" render=request

component App
  view
    main
      for number in [1] key=(number + 1)
        text "Row" testId="pattern-row"
"#;

#[test]
fn stateless_pattern_selects_the_finite_key_helper() {
    let output = tempfile::tempdir().unwrap();
    let site = output.path().join("site");
    publish_witness(PATTERN, &site, false);
    let html = std::fs::read_to_string(site.join("routes/1.html")).unwrap();
    assert!(html.contains("'key')"), "arithmetic key is lowered");
    assert_eq!(html.matches("function finite(").count(), 1, "finite helper");
}
