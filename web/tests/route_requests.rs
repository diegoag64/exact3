use exact_static_web::{build, Build};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
};

const FIXTURE_ORIGIN: &str = "https://requests.example";
const DETAIL_DOCUMENT: &str = "routes/1.html";

#[test]
fn publish_route_requests() {
    let temp = tempfile::tempdir().unwrap();
    let out = std::env::var_os("EXACT_ROUTE_REQUESTS_OUT")
        .map(PathBuf::from)
        .unwrap_or_else(|| temp.path().join("site"));
    let control = std::env::var_os("EXACT_ROUTE_REQUESTS_MAIN_OUT").map(PathBuf::from);
    let ordinary_control = std::env::var_os("EXACT_ROUTE_REQUESTS_MAIN_SRC").is_none();
    let origin =
        std::env::var("EXACT_ROUTE_REQUESTS_ORIGIN").unwrap_or_else(|_| FIXTURE_ORIGIN.to_owned());
    let app = temp.path().join("fixture");
    fs::create_dir(&app).unwrap();
    fs::write(
        app.join("app.json"),
        include_str!("route-requests/app.json"),
    )
    .unwrap();
    let mut fixtures = vec![
        (
            "ordering".to_owned(),
            include_str!("route-requests/ordering.contract").to_owned(),
        ),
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
    let mut size_failures = Vec::new();
    let limits: toml::Value =
        toml::from_str(include_str!("../ratchets/route_requests.toml")).unwrap();
    let empty = toml::Table::new();
    for (name, source) in fixtures {
        let source = source.replace(FIXTURE_ORIGIN, &origin);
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
            if name == "ordering" {
                continue;
            }
            let docs = limits["route_requests"]
                .get(&name)
                .and_then(|fixture| fixture.get(mode))
                .and_then(toml::Value::as_table)
                .unwrap_or(&empty);
            check_bytes(
                &site,
                &result.result["files"],
                docs,
                origin == FIXTURE_ORIGIN,
                &mut size_failures,
            );
            if let Some(control) = &control {
                let control = control.join(&name).join(mode);
                let launch = if ordinary_control && !development {
                    limits["route_requests"]["ordinary_launch_differences"].get(&name)
                } else {
                    None
                };
                compared += compare_publication(
                    &control,
                    &site,
                    |file| docs.contains_key(file),
                    launch.map(|digests| (origin.as_str(), digests)),
                    &mut differences,
                );
                if let ("owners8", Some(digests)) = (name.as_str(), launch) {
                    seeded_document_differs(
                        &temp.path().join("launch-seed"),
                        &control,
                        &site,
                        docs,
                        Some((&origin, digests)),
                    );
                }
            } else if name == "owners8" && !development {
                seeded_document_differs(&temp.path().join("seed"), &site, &site, docs, None);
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
        println!("{compared} files checked against the control publication");
    }
    assert!(size_failures.is_empty(), "{}", size_failures.join("\n"));
}

fn compare_publication(
    control: &Path,
    site: &Path,
    selected: impl Fn(&str) -> bool,
    launch: Option<(&str, &toml::Value)>,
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
        let agrees = if let (DETAIL_DOCUMENT, Some((origin, digests))) = (name.as_str(), launch) {
            let expected = digests.as_array().unwrap();
            assert_eq!(expected.len(), 2, "ordinary and early document digests");
            launch_digests(&control.join(&name), &site.join(&name), origin).is_some_and(|pair| {
                pair.iter()
                    .zip(expected)
                    .all(|(actual, expected)| Some(actual.as_str()) == expected.as_str())
            })
        } else if selected(&name) {
            continue;
        } else {
            fs::read(site.join(&name)).unwrap() == fs::read(control.join(&name)).unwrap()
        };
        compared += 1;
        if !agrees {
            differences.push(site.join(name).display().to_string());
        }
    }
    compared
}

fn launch_digests(control: &Path, site: &Path, origin: &str) -> Option<[String; 2]> {
    let html = [control, site].map(|path| fs::read_to_string(path).unwrap());
    if origin != FIXTURE_ORIGIN && html.iter().any(|html| html.contains(FIXTURE_ORIGIN)) {
        return None;
    }
    // The browser fixture supplies a fresh loopback port for each run.
    let normalized = html.map(|html| html.replace(origin, FIXTURE_ORIGIN));
    let [ordinary, early] = normalized.each_ref().map(|html| html.as_bytes());
    let prefix = ordinary
        .iter()
        .zip(early)
        .take_while(|(a, b)| a == b)
        .count();
    let [ordinary, early] = [ordinary, early].map(|bytes| &bytes[prefix..]);
    let suffix = ordinary
        .iter()
        .rev()
        .zip(early.iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    Some(
        [ordinary, early]
            .map(|bytes| format!("{:x}", Sha256::digest(&bytes[..bytes.len() - suffix]))),
    )
}

fn check_bytes(
    site: &Path,
    files: &serde_json::Value,
    limits: &toml::Table,
    measure: bool,
    failures: &mut Vec<String>,
) {
    let mut selected = 0;
    for file in files.as_array().unwrap() {
        let name = file["file"].as_str().unwrap();
        if !name.ends_with(".html") {
            continue;
        }
        let carries_receipt = fs::read_to_string(site.join(name))
            .unwrap()
            .contains("function routePop({key}){");
        let cap = limits.get(name);
        assert_eq!(carries_receipt, cap.is_some(), "{} {name}", site.display());
        let Some(cap) = cap else { continue };
        selected += 1;
        if !measure {
            continue;
        }
        for (index, key) in ["raw", "brotli"].into_iter().enumerate() {
            let count = file[key].as_u64().unwrap();
            let limit = cap[index].as_integer().unwrap() as u64;
            if count > limit {
                failures.push(format!(
                    "{} {name} {key}: {count} exceeds {limit}",
                    site.display()
                ));
            }
        }
    }
    assert_eq!(
        selected,
        limits.len(),
        "{} publishes each ratcheted document",
        site.display()
    );
}

fn seeded_document_differs(
    seed: &Path,
    control: &Path,
    site: &Path,
    limits: &toml::Table,
    launch: Option<(&str, &toml::Value)>,
) {
    let receipt = control.with_extension("json");
    let publication: serde_json::Value =
        serde_json::from_slice(&fs::read(&receipt).unwrap()).unwrap();
    fs::copy(receipt, seed.with_extension("json")).unwrap();
    for row in publication["files"].as_array().unwrap() {
        let name = row["file"].as_str().unwrap();
        let file = seed.join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        let mut bytes = fs::read(control.join(name)).unwrap();
        if name == DETAIL_DOCUMENT {
            bytes.push(b' ');
        }
        fs::write(file, bytes).unwrap();
    }
    let mut differences = Vec::new();
    compare_publication(
        seed,
        site,
        |file| limits.contains_key(file),
        launch,
        &mut differences,
    );
    assert_eq!(
        differences,
        [site.join(DETAIL_DOCUMENT).display().to_string()]
    );
}
