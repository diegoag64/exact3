//! Independently selected emitter mechanisms, their selection sites and minimal inputs.
use serde_json::json;
use std::{fs, path::Path, time::Instant};
#[derive(serde::Serialize, serde::Deserialize)]
struct Mechanism {
    name: String,
    selection: String,
    pre: String,
    declarations: String,
    view: String,
    post: String,
    value: String,
    read: String,
}
fn mechanisms() -> Vec<Mechanism> {
    #[derive(serde::Deserialize)]
    struct Recorded {
        order: usize,
        row: Mechanism,
    }
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/mechanisms");
    let mut rows = Vec::new();
    for entry in fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        let row: Recorded = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(
            path.file_stem().unwrap().to_str().unwrap(),
            row.row.name,
            "unknown mechanism file {}",
            path.display()
        );
        rows.push(row);
    }
    rows.sort_by_key(|r| r.order);
    for (i, row) in rows.iter().enumerate() {
        assert_eq!(
            row.order, i,
            "missing mechanism key or repeated order {i}: {}",
            row.row.name
        );
    }
    rows.into_iter().map(|r| r.row).collect()
}
fn source(rows: &[Mechanism], ids: &[usize]) -> String {
    let mut result = String::new();
    let height = if ids.iter().any(|i| rows[*i].name == "root-height") {
        " height=\"100%\""
    } else {
        ""
    };
    let routed = ids.iter().any(|i| {
        [
            "routes",
            "tabs",
            "navigation-listener",
            "region-loader",
            "owned-state",
            "owned-delayed-state",
            "routed-href",
            "url-input",
        ]
        .contains(&rows[*i].name.as_str())
    });
    if routed {
        let tabs = ids.iter().any(|i| {
            ["tabs", "owned-state", "owned-delayed-state"].contains(&rows[*i].name.as_str())
        });
        result.push_str(if tabs {"routes nav\n  tab home \"/\" render=build\n    detail \"/detail\" render=build\n  tab away \"/away\" render=build\n  notfound render=build\n"} else {"routes nav\n  home \"/\" render=build\n    away \"/away\" render=build\n    item \"/items/:id\"\n  notfound render=build\n"});
    }
    if routed && ids.iter().any(|i| rows[*i].name == "region-loader") {
        result = result.replacen("home \"/\" render=build", "home \"/\"", 1);
    }
    for &i in ids {
        result.push_str(&rows[i].pre.replace('@', &format!("m{i}")));
    }
    result.push_str("component App\n");
    for &i in ids {
        result.push_str(&rows[i].declarations.replace('@', &format!("m{i}")));
    }
    if routed {
        if let Some(i) = ids.iter().find(|i| rows[**i].name == "navigation-listener") {
            result.push_str(&format!(
                "  view\n    main navigationKey=`${{top(nav).id}}` navigate=navigatem{i}{height}\n"
            ));
        } else {
            result.push_str(&format!("  view\n    main{height}\n"));
        }
        result.push_str("      link href=\"/away\"\n        text \"Away\"\n");
    } else {
        result.push_str(&format!("  view\n    column{height}\n"));
    }
    for &i in ids {
        result.push_str(&rows[i].view.replace('@', &format!("m{i}")));
    }
    for &i in ids {
        result.push_str(&rows[i].post.replace('@', &format!("m{i}")));
    }
    result
}
fn cases(n: usize) -> Vec<Vec<usize>> {
    (0..n)
        .map(|i| vec![i])
        .chain((0..n).flat_map(|i| (i + 1..n).map(move |j| vec![i, j])))
        .collect()
}
fn publish(rows: &[Mechanism], ids: &[usize], app: &Path, out: &Path) -> exact_op::Envelope {
    fs::create_dir_all(app).unwrap();
    fs::write(
        app.join("app.json"),
        r#"{"name":"Mechanism matrix","app":{"id":"dev.exact.matrix","name":"Mechanism matrix"}}"#,
    )
    .unwrap();
    fs::write(app.join("app.contract"), source(rows, ids)).unwrap();
    let design = app.join("app.forma");
    if ids.iter().any(|i| rows[*i].name.starts_with("design-")) {
        fs::write(&design,"forma matrix\n\naxes\n  mode = normal | compact\n\ntheme\n  matrix.ink = #123456 scheme=fixed\n  matrix.mode = #123456 scheme=fixed\n    when mode=compact: #654321\n").unwrap();
    } else if design.exists() {
        fs::remove_file(design).unwrap();
    }
    exact_static_web::build(&exact_static_web::Build {
        app: app.into(),
        out: out.into(),
        development: false,
        fragment: None,
    })
}
// These four generated shapes cross the same declared unsupported boundary.
const UNSUPPORTED: &[&str] = &[
    "resource+region-loader",
    "keyed-resource+routes",
    "keyed-resource+navigation-listener",
    "keyed-resource+region-loader",
    "resource+routed-href",
    "keyed-resource+routed-href",
    "keyed-resource+url-input",
];
const REFUSAL: &str = "Unsupported pair: resource refresh + scalar routes. Scalar routed refresh needs transactional action lowering";
fn qualifies(name: &str, exit: i32, findings: &[exact_diag::Diagnostic]) -> bool {
    if UNSUPPORTED.contains(&name) {
        exit == 1 && findings.len() == 1 && findings[0].message == REFUSAL
    } else {
        exit == 0 && findings.is_empty()
    }
}
#[test]
fn every_mechanism_and_pair_publishes() {
    let start = Instant::now();
    let rows = mechanisms();
    assert!(
        rows.len() >= 73,
        "missing mechanism records: retain at least 73 known mechanisms"
    );
    let inputs = cases(rows.len());
    let temp = tempfile::tempdir().unwrap();
    let mut results = vec![];
    let mut failures = vec![];
    let mut accepted = 0;
    let output = std::env::var_os("EXACT_MATRIX_OUTPUT").map(std::path::PathBuf::from);
    for ids in &inputs {
        let name = ids
            .iter()
            .map(|i| rows[*i].name.as_str())
            .collect::<Vec<_>>()
            .join("+");
        let app = temp.path().join("app");
        let out = temp.path().join("site");
        if out.exists() {
            fs::remove_dir_all(&out).unwrap();
        }
        let result = publish(&rows, ids, &app, &out);
        if qualifies(&name, result.exit_code, &result.findings)
            && !UNSUPPORTED.contains(&name.as_str())
        {
            accepted += 1;
            if let Some(dest) = &output {
                fs::create_dir_all(dest).unwrap();
                let dest = dest.join(&name);
                if dest.exists() {
                    fs::remove_dir_all(&dest).unwrap();
                }
                fs::rename(&out, &dest).unwrap();
            }
        } else if !qualifies(&name, result.exit_code, &result.findings) {
            failures.push(format!("{name}: {:?}", result.findings));
        }
        results.push(json!({"name":name,"ids":ids,"accepted":result.exit_code==0&&result.findings.is_empty(),"unsupported":UNSUPPORTED.contains(&name.as_str())&&qualifies(&name,result.exit_code,&result.findings),"findings":result.findings}));
    }
    let receipt = json!({"mechanisms":rows.iter().enumerate().map(|(i,r)|json!({"id":format!("m{i}"),"name":r.name,"selection":r.selection,"value":r.value,"read":r.read})).collect::<Vec<_>>(),"pairs":rows.len()*(rows.len()-1)/2,"accepted":accepted,"wall_ms":start.elapsed().as_millis(),"cases":results});
    println!(
        "MATRIX mechanisms={} pairs={} accepted={accepted}/{} wall_ms={}",
        rows.len(),
        rows.len() * (rows.len() - 1) / 2,
        inputs.len(),
        start.elapsed().as_millis()
    );
    if let Some(dest) = &output {
        fs::write(
            dest.join("matrix.json"),
            serde_json::to_vec_pretty(&receipt).unwrap(),
        )
        .unwrap();
    }
    assert_eq!(
        accepted + UNSUPPORTED.len(),
        inputs.len(),
        "{}",
        failures.join("\n")
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
#[test]
fn seeded_matrix_refuses_a_missing_half_and_internal_seam_failure() {
    let rows = mechanisms();
    let inputs = cases(rows.len());
    assert_eq!(inputs.len(), rows.len() + rows.len() * (rows.len() - 1) / 2);
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("app");
    let ids = [2, 3];
    let result = publish(&rows, &ids, &app, &temp.path().join("site"));
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let html = fs::read_to_string(temp.path().join("site/index.html")).unwrap();
    let accepts = |s: &str| {
        ids.iter()
            .all(|i| s.contains(&format!("data-testid=\"m{i}\"")))
    };
    assert!(accepts(&html));
    assert!(!accepts(&html.replace("data-testid=\"m3\"", "")));
    let mut findings = vec![
        exact_static_web::usage("event attachment needs exactly one hook")
            .findings
            .remove(0),
    ];
    assert!(!qualifies("modal-command+numeric-derive", 1, &findings));
    assert!(!qualifies(UNSUPPORTED[0], 1, &findings));
    findings[0].message = REFUSAL.into();
    assert!(qualifies(UNSUPPORTED[0], 1, &findings));
    assert!(
        !qualifies(UNSUPPORTED[0], 0, &[]),
        "an awaited pair cannot silently start passing"
    );
    assert!(!qualifies("modal-command+numeric-derive", 0, &findings));
}
#[test]
fn seeded_matrix_coverage_refuses_a_missing_pair_and_repeated_publication() {
    fn complete(n: usize, inputs: &[Vec<usize>]) -> bool {
        let expected: std::collections::BTreeSet<_> = cases(n).into_iter().collect();
        let actual: std::collections::BTreeSet<_> = inputs.iter().cloned().collect();
        actual == expected && inputs.len() == n * (n + 1) / 2
    }
    for n in [8, 64] {
        let start = Instant::now();
        let inputs = cases(n);
        assert!(complete(n, &inputs));
        assert_eq!(inputs.iter().filter(|ids| ids.len() == 1).count(), n);
        assert_eq!(
            inputs.iter().filter(|ids| ids.len() == 2).count(),
            n * (n - 1) / 2
        );
        let mut missing = inputs.clone();
        missing.pop();
        assert!(!complete(n, &missing));
        let mut repeated = inputs.clone();
        repeated.push(inputs[0].clone());
        assert!(!complete(n, &repeated));
        println!(
            "MATRIX_WORK mechanisms={n} publications={} pairs={} wall_us={}",
            inputs.len(),
            n * (n - 1) / 2,
            start.elapsed().as_micros()
        );
    }
}
#[test]
fn repaired_scalar_visit_handlers_match_the_copied_runner() {
    use exact_runner::{ControlValue as C, Event as E, KeyboardEvent as K};
    let rows = mechanisms();
    let href = rows.iter().position(|r| r.name == "routed-href").unwrap();
    let mut frames = vec![];
    for (name, event, dom) in [
        (
            "controlled-input",
            E::Input(C::Text("Changed".into())),
            "input",
        ),
        ("event-key", E::Key(K::chord("Changed")), "keydown"),
        ("event-keyup", E::Keyup(K::chord("Changed")), "keyup"),
        (
            "event-capture",
            E::Keycapture(K::chord("Changed")),
            "keydown",
        ),
        (
            "event-change",
            E::Change(C::Text("Changed".into())),
            "change",
        ),
    ] {
        let id = rows.iter().position(|r| r.name == name).unwrap();
        let source = source(&rows, &[id, href])
            .lines()
            .map(|line| {
                if line.trim_start().starts_with("input ") {
                    format!("{line} testId=\"control\"\n")
                } else {
                    format!("{line}\n")
                }
            })
            .collect::<String>();
        let mut runner = exact_runner::Runner::boot(
            contract::compile(&source).unwrap(),
            (),
            exact_kernel::Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let key = runner.kernel().find_first_by_test_id("control").unwrap();
        let node = runner.kernel().node_by_key(key).unwrap().id;
        runner.dispatch(node, event).unwrap();
        assert!(runner.take_commands().is_empty());
        let key = runner
            .kernel()
            .find_first_by_test_id(&format!("m{id}"))
            .unwrap();
        let text = runner
            .kernel()
            .node_by_key(key)
            .unwrap()
            .props
            .str(exact_kernel::PropId::Text)
            .unwrap();
        assert_eq!(text, "Changed");
        frames.push(json!({"name":format!("{name}+routed-href"),"id":format!("m{id}"),"event":dom,"value":text}));
    }
    if let Some(output) = std::env::var_os("EXACT_MATRIX_OUTPUT") {
        fs::create_dir_all(&output).unwrap();
        fs::write(
            Path::new(&output).join("handlers.json"),
            serde_json::to_vec(&frames).unwrap(),
        )
        .unwrap();
    }
}
