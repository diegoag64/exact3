use exact_engine_api::*;
use exact_engine_interim::{Interim, Links, DEFAULT_VIEWPORT};
use exact_engine_shell::Shell;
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
        if app.ends_with("counter") {
            continue;
        }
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
        match Shell::from_plan(&plan, 7, Box::new(Wide), DEFAULT_VIEWPORT, Links::ALL) {
            Ok(mut shell) => {
                let report = exact_engine_slice::run_both(&mut interim, &mut shell, &app).unwrap();
                println!(
                    "{}: {} + {} observations, {} differences",
                    app.file_name().unwrap().to_str().unwrap(),
                    report.left.0.len(),
                    report.right.0.len(),
                    report.differences.len()
                );
                if app.ends_with("notes") {
                    assert_eq!(report.left.0.len(), 41);
                    assert_eq!(report.right.0.len(), 41);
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

#[test]
fn delivered_questions_and_link_refusals_match_the_interim() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let plan = contract::compile_path(&root.join("apps/hello/app.contract"))
        .unwrap()
        .encode();
    let mut shell =
        Shell::from_plan(&plan, 7, Box::new(Wide), DEFAULT_VIEWPORT, Links::CORE).unwrap();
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
    let plan = contract::compile_path(&root.join("apps/web-fixture/products/app.contract"))
        .unwrap()
        .encode();
    let shell = Shell::from_plan(&plan, 7, Box::new(Wide), DEFAULT_VIEWPORT, Links::CORE)
        .err()
        .unwrap();
    let interim = Interim::from_plan(&plan, 7, Box::new(Wide), DEFAULT_VIEWPORT, Links::CORE)
        .err()
        .unwrap();
    assert_eq!(shell, interim);
    assert!(shell.contains("router"));
}

#[test]
fn counter_awaits_instance_owned_state_and_resource_reads() {
    let app =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/web-fixture/counter/app.contract");
    let plan = contract::compile_path(&app).unwrap().encode();
    let refusal = Shell::from_plan(&plan, 7, Box::new(Wide), DEFAULT_VIEWPORT, Links::ALL).err()
        .expect("replace this awaited refusal with the counter step comparison when construction succeeds");
    assert!(
        refusal.contains("instance-owned state and resource reads"),
        "{refusal}"
    );
}

#[test]
fn delivered_development_sites_match_and_refuse_seeded_tables() {
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes");
    let (plan, map) = contract::compile_path_mapped(&app.join("app.contract")).unwrap();
    let bytes = plan.encode();
    let table = map.development_table(&bytes, &app).unwrap();
    let mut shell =
        Shell::from_plan(&bytes, 7, Box::new(Wide), DEFAULT_VIEWPORT, Links::ALL).unwrap();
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
