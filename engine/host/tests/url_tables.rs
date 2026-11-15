mod support;

use exact_engine_api::*;
use exact_engine_host::canonical_url;
use exact_engine_interim::Interim;
use exact_engine_shell::Shell;
use exact_location::*;
use exact_plan::Plan;
use std::path::Path;
use support::{variants, Entry};

fn check<E: Engine>(
    engine: &mut E,
    plan: &Plan,
    entry: Entry,
    url: &str,
    expected: &Result<String, Refusal>,
    failures: &mut Vec<String>,
) {
    let before = engine.url();
    let turns = engine.turns(0).len();
    let admitted = entry.open(plan, url);
    if !entry.agrees(plan, url, &admitted) {
        failures.push(format!(
            "{entry:?} {url}: {admitted:?} differs from reference"
        ));
    }
    let actual = match entry {
        Entry::Strict => engine.open(url),
        Entry::Web => admitted.and_then(|url| engine.open(&url)),
    };
    let name = std::any::type_name::<E>();
    if &actual != expected {
        failures.push(format!("{name} {url}: {actual:?} != {expected:?}"));
    }
    match actual {
        Ok(canonical) => {
            if engine.url() != canonical {
                failures.push(format!("{name} {url}: url() is not {canonical}"));
            }
        }
        Err(_) => {
            if engine.url() != before {
                failures.push(format!("{name} refusal changes URL: {url}"));
            }
            if engine.turns(0).len() != turns {
                failures.push(format!("{name} refusal runs a turn: {url}"));
            }
        }
    }
}

#[test]
fn routed_fixtures_and_root_urls_agree_on_both_engines() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut apps = vec![root.join("apps/notes")];
    let mut fixtures: Vec<_> = std::fs::read_dir(root.join("apps/web-fixture"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.join("app.contract").is_file())
        .collect();
    fixtures.sort();
    apps.extend(fixtures);
    let mut failures = vec![];
    let mut checked = 0;
    let mut tables = 0;
    let mut plans: Vec<_> = apps
        .iter()
        .map(|app| contract::compile_path(&app.join("app.contract")).unwrap())
        .collect();
    plans.push(
        contract::compile(
            r#"routes nav
  home "/"
  other "/other"
component Home
  derive a = searchParam(top(nav), "a")
  derive z = searchParam(top(nav), "z")
  view
    text a
"#,
        )
        .unwrap(),
    );
    for plan in plans {
        if plan.router.is_none() {
            continue;
        }
        let params: Vec<Vec<_>> = plan
            .routes
            .iter()
            .map(|r| {
                plan.str(r.pattern)
                    .split('/')
                    .filter_map(|s| s.strip_prefix(':'))
                    .map(|name| Param {
                        name,
                        kind: Kind::Text,
                        required: true,
                    })
                    .chain(plan.query_params.iter().map(|q| Param {
                        name: plan.str(q.name),
                        kind: Kind::Text,
                        required: false,
                    }))
                    .collect()
            })
            .collect();
        let rows: Vec<_> = plan
            .routes
            .iter()
            .zip(&params)
            .filter(|(r, _)| !r.notfound)
            .map(|(r, params)| Route {
                name: plan.str(r.name),
                pattern: plan.str(r.pattern),
                params,
                places: &[Place::Main],
                contexts: &[],
                default_context: None,
                outlets: &[],
                parent: r.parent.map(|p| plan.str(plan.routes[p.0 as usize].name)),
                presentation: Presentation::Column,
            })
            .collect();
        let table = Routes::new(&rows).unwrap();
        let (mut interim, mut shell) = engines(&plan);
        for row in &rows {
            let prefix = row.pattern.split(':').next().unwrap();
            let prefixes = [prefix.to_owned(), "/missing/".into(), format!("{prefix}/")];
            for prefix in prefixes {
                for capture in [
                    "", "1", "2", "a%20b", "%31", "%2f", "%ZZ", "%ff", ".", "..", "a+b", "é",
                    "%C3%A9",
                ] {
                    let mut suffixes: Vec<String> = ["", "/", "?", "?q=1", "?id=1", "?id=1&id=2"]
                        .map(str::to_owned)
                        .into();
                    for query in &plan.query_params {
                        let name = plan.str(query.name);
                        suffixes.extend([
                            format!("?{name}=storage"),
                            "?undeclared=1".into(),
                            format!("?{name}=1&{name}=2"),
                            format!("?{name}="),
                            format!("?{name}=a%20b%2b%26%C3%A9"),
                        ]);
                    }
                    if let [a, b, ..] = plan.query_params.as_slice() {
                        let (a, b) = (plan.str(a.name), plan.str(b.name));
                        suffixes.extend([format!("?{a}=1&{b}=2"), format!("?{b}=2&{a}=1")]);
                    }
                    for suffix in suffixes {
                        let url = format!("{prefix}{capture}{suffix}");
                        for raw in variants(&plan, &url) {
                            for entry in [Entry::Strict, Entry::Web] {
                                let expected = match entry {
                                    Entry::Strict => table.open(&raw).and_then(|v| table.url(&v)),
                                    Entry::Web => entry.expected(&plan, &raw),
                                };
                                check(&mut interim, &plan, entry, &raw, &expected, &mut failures);
                                check(&mut shell, &plan, entry, &raw, &expected, &mut failures);
                                checked += 1;
                            }
                        }
                    }
                }
            }
        }
        tables += 1;
    }
    println!(
        "routed fixtures: {tables} tables, {checked} entry cases, {} disagreements",
        failures.len()
    );
    assert!(tables >= 3);
    assert!(checked >= 1404);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn engines(plan: &Plan) -> (Interim, Shell) {
    use exact_engine_interim::DEFAULT_VIEWPORT;
    struct Fixed;
    impl Platform for Fixed {
        fn measure(&self, _: &str, size: f32, _: f32) -> Metrics {
            Metrics {
                width: 40.,
                height: size,
                baseline: size,
            }
        }
    }
    let bytes = plan.encode();
    (
        Interim::from_plan(
            &bytes,
            1,
            Box::new(Fixed),
            DEFAULT_VIEWPORT,
            Interim::required_links(&bytes).unwrap(),
        )
        .unwrap(),
        Shell::with_sources(
            plan.clone(),
            1,
            Box::new(|name, _| Err(format!("bind source {name}"))),
        )
        .unwrap(),
    )
}

fn constructions(plan: &Plan) -> [Result<(), String>; 2] {
    use exact_engine_interim::{Links, DEFAULT_VIEWPORT};
    struct Fixed;
    impl Platform for Fixed {
        fn measure(&self, _: &str, size: f32, _: f32) -> Metrics {
            Metrics {
                width: 40.,
                height: size,
                baseline: size,
            }
        }
    }
    let bytes = plan.encode();
    [
        Interim::from_plan(&bytes, 1, Box::new(Fixed), DEFAULT_VIEWPORT, Links::ALL).map(|_| ()),
        Shell::from_plan(&bytes, 1, Box::new(Fixed), DEFAULT_VIEWPORT, Links::ALL).map(|_| ()),
    ]
}

#[test]
fn invalid_plan_routes_refuse_construction_with_the_route_and_location_reason() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes/app.contract");
    let original = contract::compile_path(&root).unwrap();
    for (route, pattern) in [(0, "/notes/:id"), (1, "/notes/:missing"), (1, "/")] {
        let mut plan = original.clone();
        let pattern_id = exact_plan::StrId(plan.strings.len() as u32);
        plan.strings.push(pattern);
        plan.routes[route].pattern = pattern_id;
        let reason = canonical_url(&plan, None).unwrap_err();
        assert_eq!(reason.reason, Reason::Table);
        assert_eq!(reason.detail, plan.str(plan.routes[1].name));
        for actual in constructions(&plan) {
            assert_eq!(actual.unwrap_err(), reason.to_string());
        }
    }
}

#[test]
fn refusals_carry_the_location_reason_detail_and_fix() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes/app.contract");
    let plan = contract::compile_path(&root).unwrap();
    for url in [
        "/notes/1?q=1",
        "/notes/1?id=1",
        "/notes/%ZZ",
        "/notes/%ff",
        "/notes/%2f",
        "/notes/é",
    ] {
        println!("{url}: {}", canonical_url(&plan, Some(url)).unwrap_err());
    }
}
