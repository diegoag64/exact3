#[allow(dead_code)]
mod support;

fn app() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/web-fixture/pages")
}

#[test]
fn pages_navigation_slice_holds_through_the_engine() {
    let mut engine = exact_engine_interim::Interim::new(&app().join("app.contract"), 1).unwrap();
    let report = exact_engine_slice::run(&mut engine, &app()).unwrap();
    assert!(report.failures().is_empty(), "{:?}", report.failures());
    assert_eq!(report.0.len(), 15);
}

#[test]
fn pages_cold_detail_and_authored_back_cancel_through_the_engine() {
    use exact_engine_api::*;
    let mut engine = exact_engine_interim::Interim::new(&app().join("app.contract"), 1).unwrap();
    assert_eq!(engine.open("/notes/2").unwrap(), "/notes/2");
    let work = engine.take_work();
    assert_eq!(
        work.iter()
            .map(|w| (w.method.as_str(), w.url.as_str(), w.body.as_slice()))
            .collect::<Vec<_>>(),
        vec![
            ("GET", "https://notes.example/notes", &b""[..]),
            ("GET", "https://notes.example/notes/2", &b""[..])
        ]
    );
    let Answered::Node(Some(back)) = engine
        .sync(Question::Find {
            test_id: "back".into(),
        })
        .unwrap()
    else {
        panic!("cold detail needs its authored Back button")
    };
    assert_eq!(engine.post(Event::Press { node: back }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(engine.url(), "/");
    assert_eq!(
        engine.take_cancelled(),
        vec![exact_engine_interim::Interim::info(&work[1].capability).ticket]
    );
    assert_eq!(
        engine.deliver(
            &work[1].capability,
            Reply::Response {
                status: 200,
                headers: vec![],
                body: std::fs::read(app().join("data/note-2.json")).unwrap(),
            }
        ),
        Verdict::Cancelled
    );
    assert_eq!(
        engine
            .sync(Question::Find {
                test_id: "title".into()
            })
            .unwrap(),
        Answered::Node(None)
    );
    assert!(engine.take_work().is_empty());
}

#[test]
#[ignore = "Route-derived resource and Navigation API lowering is not implemented"]
fn pages_builds_its_first_paint() {
    let temp = tempfile::tempdir().unwrap();
    let options = support::options(&app(), &temp.path().join("site"));
    let result = exact_static_web::build(&options);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    assert!(options.out.join("index.html").exists());
}

fn route(name: &'static str, pattern: &'static str) -> exact_location::Route<'static> {
    use exact_location::*;
    Route {
        name,
        pattern,
        params: if name == "note" {
            &[Param {
                name: "id",
                kind: Kind::Text,
                required: true,
            }]
        } else {
            &[]
        },
        places: &[Place::Main],
        contexts: &[],
        default_context: None,
        outlets: &[],
        parent: None,
        presentation: Presentation::Column,
    }
}

#[test]
#[ignore = "Await loc on main: root route admission in location/"]
fn pages_location_accepts_its_routes_table() {
    let mut detail = route("note", "/notes/:id");
    detail.parent = Some("notes");
    let rows = Box::leak(Box::new([route("notes", "/"), detail]));
    exact_location::Routes::new(rows).unwrap();
}

#[test]
#[ignore = "Await loc on main: engine URL refusal and canonical encoding conform to location/"]
fn pages_generated_urls_agree_with_location() {
    use exact_engine_api::Engine;
    // The detail-only table isolates codec differences from the root-table refusal.
    let rows = Box::leak(Box::new([route("note", "/notes/:id")]));
    let table = exact_location::Routes::new(rows).unwrap();
    let mut differences = vec![];
    let mut checked = 0;
    for prefix in ["/notes/", "/missing/", "/notes//"] {
        for parameter in [
            "1", "2", "a%20b", "%31", "%2f", "%ZZ", "%ff", ".", "..", "a+b", "é", "%C3%A9",
        ] {
            for suffix in ["", "/", "?", "?q=1", "?id=1", "?id=1&id=2"] {
                let url = format!("{prefix}{parameter}{suffix}");
                let expected = table.open(&url).and_then(|value| table.url(&value)).ok();
                let mut engine =
                    exact_engine_interim::Interim::new(&app().join("app.contract"), 1).unwrap();
                let actual = engine.open(&url).ok();
                if actual != expected {
                    differences.push(format!("{url:?}: engine={actual:?}, location={expected:?}"));
                }
                checked += 1;
            }
        }
    }
    println!(
        "pages URL domain: {checked} URLs, {} disagreements",
        differences.len()
    );
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}
