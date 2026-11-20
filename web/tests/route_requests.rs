use exact_static_web::{build, Build};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[test]
fn publish_route_requests() {
    let temp = tempfile::tempdir().unwrap();
    let out = std::env::var_os("EXACT_ROUTE_REQUESTS_OUT")
        .map(PathBuf::from)
        .unwrap_or_else(|| temp.path().join("site"));
    let control = std::env::var_os("EXACT_ROUTE_REQUESTS_MAIN_OUT").map(PathBuf::from);
    let origin = std::env::var("EXACT_ROUTE_REQUESTS_ORIGIN")
        .unwrap_or_else(|_| "https://requests.example".to_owned());
    let app = temp.path().join("fixture");
    fs::create_dir(&app).unwrap();
    fs::write(
        app.join("app.json"),
        include_str!("route-requests/app.json"),
    )
    .unwrap();
    let mut fixtures = vec![
        (
            "requests".to_owned(),
            include_str!("route-requests/app.contract").to_owned(),
        ),
        (
            "control".to_owned(),
            include_str!("route-requests/control.contract").to_owned(),
        ),
        (
            "route-gate".to_owned(),
            include_str!("route-requests/route-gate.contract").to_owned(),
        ),
        (
            "route-gate-reversed".to_owned(),
            include_str!("route-requests/route-gate.contract").replace(
                r#"route.name == "detail" and query != "mute""#,
                r#"query != "mute" and route.name == "detail""#,
            ),
        ),
    ];
    for count in [8, 64] {
        let mut source = String::from(
            "routes nav\n  list \"/\" render=build\n    detail \"/items/:id\" render=request\n",
        );
        for index in 2..count {
            use std::fmt::Write;
            writeln!(source, "    filler{index} \"/filler-{index}\" render=build").unwrap();
        }
        source.push_str(include_str!("route-requests/ownership.contract"));
        fixtures.push((format!("owners{count}"), source));
    }
    for count in [2, 16] {
        let mut rows = String::new();
        let mut view = String::new();
        use std::fmt::Write;
        for index in 0..count {
            let argument = if index == 0 {
                "route.params.id".to_owned()
            } else {
                format!(r#"searchParam(route, "q") + "-{index}""#)
            };
            writeln!(rows, "  resource answer{index} = item({argument}) when detail as shape Reply else empty()").unwrap();
            writeln!(
                view,
                "        text answer{index}.value testId=\"shared-{index}\""
            )
            .unwrap();
        }
        fixtures.push((
            format!("shared{count}"),
            format!(
                r#"routes nav
  list "/" render=build
    detail "/items/:id" render=request
shape Reply
  value: string
source item(id: string) as shape Reply
  url "https://requests.example/api/item/{{id}}"
component App
  derive route = top(nav)
  derive detail = route.name == "detail"
{rows}  view
    main
      if detail
{view}      else
        link href="/items/7?q=blue" testId="item-link"
          text "Item 7"
"#
            ),
        ));
    }
    let ownership = fixtures
        .iter()
        .find(|(name, _)| name == "owners8")
        .unwrap()
        .1
        .clone();
    let controls = ownership
        .replace("  view\n", "  state selected = false\n  action choose(value: bool)\n    selected = value\n  state draft = \"initial\"\n  action edit(value: string)\n    draft = value\n  view\n")
        .replace("        text id", "        input type=\"checkbox\" checked=selected change=choose aria-label=\"Selected\"\n        input type=\"password\" value=draft change=edit aria-label=\"Draft\" testId=\"draft\"\n        text draft testId=\"draft-result\"\n        text id");
    let visit = ownership
        .replace("item(id: string)", "item(id: string, tab: string)")
        .replace("/api/item/{id}", "/api/item/{id}?tab={tab}")
        .replace("item(id) when detail", "item(id, route.tab) when detail")
        .replace("when detail and query != \"mute\"", "when false");
    let router_visit = visit
        .replace("route.tab", "nav.tab")
        .replace("  list ", "  tab list ")
        .replace(
            "\nshape Reply",
            "\n  tab other \"/other\" render=build\nshape Reply",
        );
    fixtures.extend([
        ("controls".to_owned(), controls),
        ("visit".to_owned(), visit),
        ("router-visit".to_owned(), router_visit),
        ("legacy".to_owned(), ownership.replace("detail", "legacy")),
        (
            "preparation".to_owned(),
            ownership.replace(
                "extra(id, query) when detail and query != \"mute\"",
                "extra(id, encodeRouteSegment(query)) when detail and query != \"\"",
            ),
        ),
        (
            "state-preparation".to_owned(),
            ownership
                .replace(
                    "extra(id, query) when detail and query != \"mute\"",
                    "extra(id, encodeRouteSegment(query + suffix)) when detail and query != \"\"",
                )
                .replace("state suffix = \"local\"", "state suffix = \"\""),
        ),
    ]);
    let mut compared = 0;
    let mut differences = Vec::new();
    for (name, source) in fixtures {
        let source = source.replace("https://requests.example", &origin);
        fs::write(app.join("app.contract"), source).unwrap();
        for (mode, development) in [("release", false), ("development", true)] {
            let site = out.join(&name).join(mode);
            let result = build(&Build {
                app: app.clone(),
                out: site.clone(),
                development,
                fragment: None,
            });
            assert_eq!(result.exit_code, 0, "{name}/{mode}: {:?}", result.findings);
            fs::write(site.with_extension("json"), result.result.to_string()).unwrap();
            if let Some(control) = &control {
                let selected = !matches!(
                    name.as_str(),
                    "control" | "visit" | "router-visit" | "state-preparation"
                );
                compared += compare_publication(
                    &control.join(&name).join(mode),
                    &site,
                    selected,
                    &mut differences,
                );
            }
            if name == "requests" && origin == "https://requests.example" {
                check_bytes(mode, &result.result["files"]);
            }
        }
    }
    if control.is_some() {
        assert!(
            compared >= 100,
            "the fixture matrix compared only {compared} files"
        );
        assert!(
            differences.is_empty(),
            "{compared} files compared with the control publication:\n{}",
            differences.join("\n")
        );
        println!("{compared} files match the control publication byte for byte");
    }
}

fn compare_publication(
    control: &Path,
    site: &Path,
    selected: bool,
    differences: &mut Vec<String>,
) -> usize {
    let files = |path: &Path| {
        let receipt: serde_json::Value =
            serde_json::from_slice(&fs::read(path.with_extension("json")).unwrap()).unwrap();
        receipt["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["file"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    let actual = files(site);
    assert_eq!(
        files(control),
        actual,
        "{} publishes the same files",
        site.display()
    );
    let mut compared = 0;
    for name in actual {
        if selected && name == "routes/1.html" {
            continue;
        }
        compared += 1;
        if fs::read(site.join(&name)).unwrap() != fs::read(control.join(&name)).unwrap() {
            differences.push(site.join(name).display().to_string());
        }
    }
    compared
}

fn check_bytes(mode: &str, files: &serde_json::Value) {
    let caps: toml::Value =
        toml::from_str(include_str!("../ratchets/route_requests.toml")).unwrap();
    let caps = &caps["route_requests"];
    let detail = files
        .as_array()
        .unwrap()
        .iter()
        .find(|file| file["file"] == "routes/1.html")
        .expect("the detail document publishes");
    let within = |key: &str, count: u64| count <= caps[mode][key].as_integer().unwrap() as u64;
    for key in ["raw", "brotli"] {
        let count = detail[key]
            .as_u64()
            .expect("the publisher counts document bytes");
        assert!(
            within(key, count),
            "{mode} detail {key}: {count} exceeds {}",
            caps[mode][key]
        );
        assert!(!within(
            key,
            caps[mode][key].as_integer().unwrap() as u64 + 1
        ));
    }
}
