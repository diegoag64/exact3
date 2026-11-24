use exact_engine_api::*;
use exact_engine_interim::{Interim, Links, DEFAULT_VIEWPORT};
use exact_engine_shell::{Links as ShellLinks, Shell};
use std::path::Path;
struct Wide;
impl Platform for Wide {
    fn measure(&self, text: &str, size: f32, width: f32) -> Metrics {
        let natural = text.chars().count() as f32 * size * 0.91;
        let lines = if width > 0. {
            (natural / width).ceil().max(1.)
        } else {
            text.chars().count().max(1) as f32
        };
        Metrics {
            width: natural.min(width),
            height: size * 1.7 * lines,
            baseline: size * 1.3,
        }
    }
}
#[test]
fn delivered_slices_agree_step_by_step() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut failures = vec![];
    let mut apps = vec![root.join("apps/notes")];
    let mut fixtures: Vec<_> = std::fs::read_dir(root.join("apps/web-fixture"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.join("slice.toml").is_file())
        .collect();
    fixtures.sort();
    apps.extend(fixtures);
    for app in apps {
        let plan = contract::compile_path(&app.join("app.contract"))
            .unwrap()
            .encode();
        let selected = Shell::required_links(&plan).unwrap();
        let expected = Interim::required_links(&plan).unwrap();
        macro_rules! same { ($($field:ident),*) => {$(
            assert_eq!(selected.$field.is_some(), expected.$field.is_some(), "{}", stringify!($field));
        )*}; }
        same!(
            router,
            lists,
            canvas,
            format,
            geometry,
            keyframes,
            surface_answer,
            grants,
            text_axes
        );
        let mut interim =
            Interim::from_plan(&plan, 7, Box::new(Wide), DEFAULT_VIEWPORT, Links::ALL).unwrap();
        match Shell::from_plan(&plan, 7, Box::new(Wide), DEFAULT_VIEWPORT, ShellLinks::ALL) {
            Ok(mut shell) => {
                let report = exact_engine_slice::run_both(&mut interim, &mut shell, &app).unwrap();
                if app.ends_with("counter") {
                    assert_eq!(report.left.0.len(), 3);
                    assert_eq!(report.right.0.len(), 3);
                    failures.extend(report.left.failures());
                    failures.extend(report.right.failures());
                }
                println!(
                    "{}: {} + {} observations, {} differences",
                    app.file_name().unwrap().to_str().unwrap(),
                    report.left.0.len(),
                    report.right.0.len(),
                    report.differences.len()
                );
                if app.ends_with("notes") {
                    assert_eq!(report.left.0.len(), 42);
                    assert_eq!(report.right.0.len(), 42);
                    failures.extend(report.left.failures());
                    failures.extend(report.right.failures());
                }
                failures.extend(
                    report
                        .differences
                        .into_iter()
                        .map(|s| format!("{}: {s}", app.file_name().unwrap().to_str().unwrap())),
                );
            }
            Err(e) => failures.push(format!(
                "{}: construction: {e}",
                app.file_name().unwrap().to_str().unwrap()
            )),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[cfg(debug_assertions)]
#[test]
fn delivered_questions_refuse_a_missing_site_table() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let plan = contract::compile_path(&root.join("apps/hello/app.contract"))
        .unwrap()
        .encode();
    let mut shell =
        Shell::from_plan(&plan, 7, Box::new(Wide), DEFAULT_VIEWPORT, ShellLinks::CORE).unwrap();
    shell.open("/").unwrap();
    assert_eq!(shell.sync(Question::Sources), Ok(Answered::Texts(vec![])));
    let revision = shell.take_revision().unwrap().unwrap();
    let node = revision.nodes.first().expect("hello has a root").node;
    assert_eq!(
        shell.sync(Question::Site { node }),
        Err(Verdict::AppRefused)
    );
    assert_eq!(
        shell.sync(Question::SetToken {
            name: "ink".into(),
            value: "#ffffff".into()
        }),
        Err(Verdict::AppRefused)
    );
}

#[test]
fn delivered_link_refusals_match_the_interim() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let plan = contract::compile_path(&root.join("apps/web-fixture/products/app.contract"))
        .unwrap()
        .encode();
    let shell = Shell::from_plan(&plan, 7, Box::new(Wide), DEFAULT_VIEWPORT, ShellLinks::CORE)
        .err()
        .unwrap();
    let interim = Interim::from_plan(&plan, 7, Box::new(Wide), DEFAULT_VIEWPORT, Links::CORE)
        .err()
        .unwrap();
    assert_eq!(shell, interim);
    assert!(shell.contains("router"));
}

#[cfg(debug_assertions)]
#[test]
fn delivered_development_sites_match_and_refuse_seeded_tables() {
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes");
    let (plan, map) = contract::compile_path_mapped(&app.join("app.contract")).unwrap();
    let bytes = plan.encode();
    let table = map.development_table(&bytes, &app).unwrap();
    let mut shell =
        Shell::from_plan(&bytes, 7, Box::new(Wide), DEFAULT_VIEWPORT, ShellLinks::ALL).unwrap();
    let mut interim =
        Interim::from_plan(&bytes, 7, Box::new(Wide), DEFAULT_VIEWPORT, Links::ALL).unwrap();
    let other = contract::compile("component App\n  view\n    text \"other\"\n").unwrap();
    let wrong = {
        let (_, map) = contract::compile_path_mapped(&app.join("app.contract")).unwrap();
        map.development_table(&other.encode(), &app).unwrap()
    };
    for seed in [&table[..table.len() - 1], &wrong] {
        let a = shell.development_sites(seed).unwrap_err();
        let b = interim.development_sites(seed).unwrap_err();
        assert_eq!(a, b);
    }
    shell.development_sites(&table).unwrap();
    interim.development_sites(&table).unwrap();
    shell.open("/").unwrap();
    interim.open("/").unwrap();
    let q = Question::Find {
        test_id: "list".into(),
    };
    let a = shell.sync(q.clone()).unwrap();
    assert_eq!(a, interim.sync(q).unwrap());
    let Answered::Node(Some(node)) = a else {
        panic!("list is mounted");
    };
    assert_eq!(
        shell.sync(Question::Site { node }),
        interim.sync(Question::Site { node })
    );
    assert_eq!(
        shell.sync(Question::Sources),
        interim.sync(Question::Sources)
    );
}

#[test]
fn module_replies_check_the_declared_list_maximum_before_settlement() {
    let source = r#"component App
  resource readings = readings() as shape number[2] else empty()
  view
    column
      text readings.length.toString() testId="count"
      text (match failure(readings) { case some(why) => why.code, case none => "ok" }) testId="status"
      text (match failure(readings) { case some(why) => why.message, case none => "" }) testId="refusal"
"#;
    let plan = contract::compile(source).unwrap().redecode().unwrap();
    let read = |shell: &mut Shell, test_id: &str| {
        let Answered::Node(Some(node)) = shell
            .sync(Question::Find {
                test_id: test_id.into(),
            })
            .unwrap()
        else {
            panic!("missing {test_id}");
        };
        let Answered::Texts(text) = shell.sync(Question::Text { node }).unwrap() else {
            panic!("missing text for {test_id}");
        };
        text.join("")
    };
    for (body, count, status) in [(&b"[1,2]"[..], "2", "ok"), (&b"[1,2,3]"[..], "0", "shape")] {
        let mut shell = Shell::with_sources(
            plan.clone(),
            1,
            Box::new(|_, _| Ok(exact_runner::Request::get("https://bounds.example/rows"))),
        )
        .unwrap();
        shell.open("/").unwrap();
        let work = shell.take_work();
        assert_eq!(work.len(), 1);
        assert_eq!(
            shell.deliver(
                &work[0].capability,
                Reply::Response {
                    status: 200,
                    headers: vec![],
                    body: body.to_vec(),
                }
            ),
            Verdict::Accepted
        );
        assert_eq!(read(&mut shell, "count"), count);
        assert_eq!(read(&mut shell, "status"), status);
        if status == "shape" {
            let text = read(&mut shell, "refusal");
            assert!(
                text.contains("list: list length 3 exceeds the declared maximum 2"),
                "{text}"
            );
        }
    }
}
