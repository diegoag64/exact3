use exact_engine_api::*;
use exact_engine_host::canonical_url;
use exact_engine_interim::{Interim, Links, DEFAULT_VIEWPORT};
use exact_engine_shell::Shell;
use exact_location::Reason;
use exact_plan::Plan;
use std::path::Path;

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
        Shell::from_plan(&bytes, 1, Box::new(Fixed), DEFAULT_VIEWPORT, Links::ALL).unwrap(),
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
fn authored_refused_url_rolls_back_shell_and_names_interim_failure() {
    let plan = contract::compile(
        r#"routes nav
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
"#,
    )
    .unwrap();
    let (mut interim, mut shell) = engines(&plan);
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
    let error =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| press(&mut interim))).unwrap_err();
    let message = error
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| error.downcast_ref::<&str>().copied())
        .unwrap();
    assert!(message.contains("/?colour=red"), "{message}");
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
