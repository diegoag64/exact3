mod support;

use exact_engine_api::*;
use exact_engine_host::canonical_url;
use exact_engine_interim::{Interim, Links, DEFAULT_VIEWPORT};
use exact_engine_shell::{Links as ShellLinks, Shell};
use exact_location::Reason;
use exact_plan::Plan;
use std::path::Path;
use support::{variants, Entry};

fn root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}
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
fn engines(plan: &Plan) -> (Interim, Shell) {
    let bytes = plan.encode();
    (
        Interim::from_plan(&bytes, 1, Box::new(Fixed), DEFAULT_VIEWPORT, Links::ALL).unwrap(),
        Shell::from_plan(
            &bytes,
            1,
            Box::new(Fixed),
            DEFAULT_VIEWPORT,
            ShellLinks::ALL,
        )
        .unwrap(),
    )
}
#[test]
fn products_delivered_query_is_declared_by_reading_it() {
    let app = root().join("apps/web-fixture/products");
    let plan = contract::compile_path(&app.join("app.contract")).unwrap();
    println!("products plan: {} bytes", plan.encode().len());
    let (mut interim, mut shell) = engines(&plan);
    let url = "/products?category=storage";
    for actual in [interim.open(url), shell.open(url)] {
        assert!(same_query_result(&plan, url, &actual));
        assert_eq!(actual.unwrap(), url);
    }
    for actual in [
        interim.open("/products?colour=red"),
        shell.open("/products?colour=red"),
    ] {
        assert!(same_query_result(&plan, "/products?colour=red", &actual));
        assert_eq!(actual.unwrap_err().reason, Reason::UnknownParameter);
    }
}
#[test]
fn unused_query_table_costs_hello_no_plan_bytes() {
    assert!(format!("{:?}", Plan::default()).contains("query_params: []"));
    let plan = contract::compile_path(&root().join("apps/hello/app.contract")).unwrap();
    assert!(hello_bytes(&plan.encode()));
    assert_eq!(plan.encode().len(), 442);
    assert!(plan.query_params.is_empty());
    assert!(Interim::required_links(&plan.encode())
        .unwrap()
        .router
        .is_none());
    assert!(Shell::required_links(&plan.encode())
        .unwrap()
        .router
        .is_none());
    assert!(plan.router.is_none());
    assert!(canonical_url(&plan, None).is_err());
}
#[test]
fn contract_route_identifier_constructs_on_both_engines() {
    let plan = contract::compile(
        r#"routes nav
  webDeck "/"
component Home
  view
    text "home"
"#,
    )
    .unwrap();
    let (mut interim, mut shell) = engines(&plan);
    assert_eq!(interim.open("/").unwrap(), "/");
    assert_eq!(shell.open("/").unwrap(), "/");
}
#[test]
fn refusal_fixture_names_the_location_reason_and_plain_fix() {
    let plan =
        contract::compile_path(&root().join("diag/fixtures/session.refused/input/app.contract"))
            .unwrap();
    let refusal = canonical_url(&plan, Some("/nowhere")).unwrap_err();
    let record = exact_diag::catalog::ENTRIES
        .iter()
        .find(|e| e.id.name == "session.refused")
        .unwrap()
        .record;
    let fixture: serde_json::Value = serde_json::from_str(record).unwrap();
    assert_eq!(
        fixture["message"],
        format!(
            "the engine refused the URL: {:?}: {}",
            refusal.reason, refusal.detail
        )
    );
    assert_eq!(fixture["actual"], refusal.fix);
}
#[test]
fn computed_search_parameter_name_says_to_use_a_literal() {
    let error = contract::compile(
        r#"routes nav
  home "/"
component Home
  state key = "q"
  derive q = searchParam(top(nav), key)
  view
    text q
"#,
    )
    .unwrap_err();
    assert!(error.to_string().contains("literal"), "{error}");
}

#[test]
fn authored_refused_url_rolls_back_both_engines_and_names_the_cause() {
    let source = r#"routes nav
  home "/"
component Home
  state value = "before"
  action bad()
    value = "after"
    nav = push(nav, "/?colour=red")
  view
    column
      button "go" press=bad() testId="go"
      text value testId="value"
"#;
    let plan = contract::compile(source).unwrap();
    let (_, mut shell) = engines(&plan);
    let app = std::env::temp_dir().join(format!("exact-refused-url-{}", std::process::id()));
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(app.join("app.contract"), source).unwrap();
    let mut interim = Interim::new(&app.join("app.contract"), 1).unwrap();
    std::fs::remove_dir_all(app).unwrap();
    fn press<E: Engine>(engine: &mut E) -> Verdict {
        let Answered::Node(Some(node)) = engine
            .sync(Question::Find {
                test_id: "go".into(),
            })
            .unwrap()
        else {
            panic!("missing button")
        };
        assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
        engine.run()
    }
    interim.open("/").unwrap();
    shell.open("/").unwrap();
    let before = shell.url();
    assert_eq!(press(&mut shell), Verdict::CommitRefused);
    assert_eq!(shell.url(), before);
    let turn = shell.turns(0).pop().unwrap();
    assert!(turn.writes.is_empty());
    assert!(turn.released.is_empty());
    let before = interim.walk().unwrap();
    assert_eq!(press(&mut interim), Verdict::CommitRefused);
    assert_eq!(interim.url(), shell.url());
    assert_eq!(interim.walk().unwrap(), before);
    let turn = interim.turns(0).pop().unwrap();
    assert!(turn.writes.is_empty());
    assert!(turn.released.is_empty());
    let message = interim
        .detail(turn.index)
        .unwrap()
        .refusal
        .as_deref()
        .unwrap();
    assert!(
        message.contains("UnknownParameter") && message.contains("colour"),
        "{message}"
    );
}

#[test]
fn query_declarations_are_sorted_unique_and_apply_to_every_route() {
    let plan = contract::compile(
        r#"routes nav
  home "/"
  other "/other"
component Home
  derive z = searchParam(top(nav), "z")
  derive a = searchParam(top(nav), "a")
  derive again = searchParam(top(nav), "z")
  view
    text z
"#,
    )
    .unwrap();
    let bytes = plan.encode();
    let plan = Plan::decode(&bytes).unwrap();
    let names: Vec<_> = plan.query_params.iter().map(|q| plan.str(q.name)).collect();
    assert_eq!(names, ["a", "z"]);
    let (mut interim, mut shell) = engines(&plan);
    for path in ["/", "/other"] {
        let raw = format!("{path}?z=a%2bb&a=");
        let expected = format!("{path}?a=&z=a%2Bb");
        assert_eq!(canonical_url(&plan, Some(&raw)).unwrap(), expected);
        assert_eq!(interim.open(&raw).unwrap(), expected);
        assert_eq!(shell.open(&raw).unwrap(), expected);
        assert_eq!(
            canonical_url(&plan, Some(&format!("{path}?a=1&%61=2")))
                .unwrap_err()
                .reason,
            Reason::Duplicate
        );
    }
}

fn same_query_result(
    plan: &Plan,
    raw: &str,
    actual: &Result<String, exact_location::Refusal>,
) -> bool {
    canonical_url(plan, Some(raw)).as_ref() == actual.as_ref()
}
#[test]
fn seeded_undeclared_key_admitted_is_refused() {
    let plan =
        contract::compile_path(&root().join("apps/web-fixture/products/app.contract")).unwrap();
    let raw = "/products?colour=red";
    assert_eq!(
        canonical_url(&plan, Some(raw)).unwrap_err().reason,
        Reason::UnknownParameter
    );
    assert!(!same_query_result(&plan, raw, &Ok(raw.into())));
}
#[test]
fn seeded_declared_key_dropped_from_canonical_spelling_is_refused() {
    let plan =
        contract::compile_path(&root().join("apps/web-fixture/products/app.contract")).unwrap();
    let raw = "/products?category=storage";
    assert_eq!(canonical_url(&plan, Some(raw)).unwrap(), raw);
    assert!(!same_query_result(&plan, raw, &Ok("/products".into())));
}
fn hello_bytes(bytes: &[u8]) -> bool {
    bytes.len() <= 442
}
#[test]
fn seeded_unused_query_table_growth_is_refused() {
    let plan = contract::compile_path(&root().join("apps/hello/app.contract")).unwrap();
    let mut bytes = plan.encode();
    assert!(hello_bytes(&bytes));
    bytes.extend_from_slice(&0u32.to_le_bytes());
    assert!(!hello_bytes(&bytes));
    assert!(Plan::decode(&bytes).is_err());
}

#[test]
fn query_entries_follow_the_reference_product() {
    let plan =
        contract::compile_path(&root().join("apps/web-fixture/products/app.contract")).unwrap();
    let (mut interim, mut shell) = engines(&plan);
    let mut failures = vec![];
    let mut checked = 0;
    for path in ["/products", "/missing"] {
        for suffix in [
            "",
            "?category=storage",
            "?category=a%2bb",
            "?category=%ZZ",
            "?category=%FF",
            "?category=1&category=2",
        ] {
            for raw in variants(&plan, &format!("{path}{suffix}")) {
                for entry in [Entry::Strict, Entry::Web] {
                    let actual = entry.open(&plan, &raw);
                    if !entry.agrees(&plan, &raw, &actual) {
                        failures.push(format!("{entry:?} {raw}: {actual:?}"));
                    }
                    if let Ok(url) = actual {
                        for result in [interim.open(&url), shell.open(&url)] {
                            if result.as_ref() != Ok(&url) {
                                failures
                                    .push(format!("{entry:?} {raw}: engine {result:?} != {url}"));
                            }
                        }
                    }
                    checked += 1;
                }
            }
        }
    }
    println!(
        "query entry product: {checked} cases; {} disagreements",
        failures.len()
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn seeded_web_and_strict_entry_mutations_are_refused() {
    let plan =
        contract::compile_path(&root().join("apps/web-fixture/products/app.contract")).unwrap();
    for (seed, entry, raw, wrong) in [
        (
            "strict admits undeclared",
            Entry::Strict,
            "/products?campaign=tag",
            "/products?campaign=tag",
        ),
        (
            "web keeps undeclared",
            Entry::Web,
            "/products?campaign=tag",
            "/products?campaign=tag",
        ),
        (
            "web drops declared",
            Entry::Web,
            "/products?category=storage&campaign=tag",
            "/products",
        ),
        (
            "web drops reserved",
            Entry::Web,
            "/products?_campaign=tag",
            "/products",
        ),
        (
            "web admits bad declared value",
            Entry::Web,
            "/products?category=%ZZ",
            "/products?category=%25ZZ",
        ),
        (
            "strict admits valueless undeclared",
            Entry::Strict,
            "/products?campaign",
            "/products",
        ),
        (
            "strict admits malformed name",
            Entry::Strict,
            "/products?%ZZ=%FF",
            "/products",
        ),
        (
            "strict admits empty pair",
            Entry::Strict,
            "/products?category=storage&",
            "/products?category=storage",
        ),
        (
            "web keeps valueless declared",
            Entry::Web,
            "/products?category",
            "/products?category=",
        ),
    ] {
        assert!(
            entry.agrees(&plan, raw, &entry.open(&plan, raw)),
            "{seed}: control"
        );
        assert!(!entry.agrees(&plan, raw, &Ok(wrong.into())), "{seed}");
        println!("seed refused: {seed}");
    }
}

#[test]
fn outside_query_spellings_drop_only_unkept_pairs() {
    let plan =
        contract::compile_path(&root().join("apps/web-fixture/products/app.contract")).unwrap();
    for (query, canonical) in [
        ("ref", ""),
        ("utm_source=x&gclid", ""),
        ("%ZZ=1", ""),
        ("a%=1", ""),
        ("%ZZ=%FF", ""),
        ("%FF=%ZZ", ""),
        ("%5F%=bad", ""),
        ("&", ""),
        ("category=storage&&campaign=tag", "?category=storage"),
        ("category=storage&", "?category=storage"),
        ("&category=storage", "?category=storage"),
    ] {
        let raw = format!("/products?{query}");
        assert_eq!(
            Entry::Web.open(&plan, &raw).unwrap(),
            format!("/products{canonical}")
        );
        assert!(Entry::Strict.open(&plan, &raw).is_err(), "{raw}");
    }
    for query in [
        "category",
        "%63ategory",
        "_context",
        "_campaign",
        "%5Fcampaign",
    ] {
        let raw = format!("/products?{query}");
        for entry in [Entry::Strict, Entry::Web] {
            assert_eq!(entry.open(&plan, &raw).unwrap_err().reason, Reason::Syntax);
        }
    }
    for entry in [Entry::Strict, Entry::Web] {
        assert_eq!(entry.open(&plan, "/products?").unwrap(), "/products");
        assert_eq!(
            entry
                .open(&plan, "/products?ref#section")
                .unwrap_err()
                .reason,
            Reason::Syntax
        );
    }
}

#[test]
fn web_entry_preserves_reserved_names_and_strict_url_validation() {
    let plan =
        contract::compile_path(&root().join("apps/web-fixture/products/app.contract")).unwrap();
    for raw in [
        "/products?%63ampaign=%ZZ&%63ategory=a%2bb",
        "/products?campaign=%FF&category=storage",
        "/products?campaign=raw space&category=storage",
        "/products?campaign=é&category=storage",
        "/products?campaign=one&campaign=%ZZ",
        "/products?%5Fcampaign=tag",
        "/products?_context=%2Fproducts",
        "/products?_outlet.unknown=%2Fproducts",
        "/products?_outlet.=value",
        "/products?%ZZ=value",
        "/products?%FF=value",
        "/products?campaign",
        "/products?campaign=tag&",
        "/products?campaign=tag#fragment",
        "/products?category=storage&%63ategory=other&campaign=%ZZ",
    ] {
        let actual = Entry::Web.open(&plan, raw);
        assert!(Entry::Web.agrees(&plan, raw, &actual), "{raw}: {actual:?}");
        assert!(Entry::Strict.open(&plan, raw).is_err(), "{raw}");
    }
}
