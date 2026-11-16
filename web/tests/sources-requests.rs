use exact_engine_api::*;
use exact_engine_interim::{Interim, Links};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    io::Write,
    path::{Path, PathBuf},
};
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}
const SOURCE: &str = include_str!("../../apps/web-fixture/requests/app.contract");
struct Mono;
impl Platform for Mono {
    fn measure(&self, text: &str, size: f32, _: f32) -> Metrics {
        Metrics {
            width: text.len() as f32 * size / 2.,
            height: size,
            baseline: size * 0.8,
        }
    }
}
fn boot(source: &str) -> Interim {
    Interim::from_plan(
        &contract::compile(source).unwrap().encode(),
        1,
        Box::new(Mono),
        Viewport {
            width: 390.,
            height: 844.,
            font: 17.,
        },
        Links::ALL,
    )
    .unwrap()
}
fn texts(e: &mut Interim) -> BTreeMap<String, String> {
    [
        "draft", "answer", "reading", "busy", "broken", "failure", "saved",
    ]
    .into_iter()
    .map(|id| {
        let text = match e.sync(Question::Find { test_id: id.into() }).unwrap() {
            Answered::Node(Some(node)) => match e.sync(Question::Text { node }).unwrap() {
                Answered::Texts(t) => t.join(""),
                _ => panic!("text"),
            },
            _ => "missing".into(),
        };
        (id.into(), text)
    })
    .collect()
}
fn request<C>(w: &Work<C>) -> Value {
    let authority = w.url.find("://").unwrap() + 3;
    let path = w.url[authority..]
        .find('/')
        .map_or("/", |i| &w.url[authority + i..]);
    json!({"method":w.method,"url":w.url,"path":path,
        "headers":w.headers.iter().map(|(n,v)|(n.to_ascii_lowercase(),v.clone())).collect::<BTreeMap<_,_>>(),
        "body":String::from_utf8(w.body.clone()).unwrap()})
}

fn journey(source: &str) -> Value {
    let mut e = boot(source);
    e.open("/").unwrap();
    let mut work = e.take_work();
    assert_eq!(work.len(), 1);
    let mut requests = vec![request(&work[0])];
    let mut frames = vec![texts(&mut e)];
    let steps = json!([{"reply":"first"},{"press":"save"},{"reply":"saved"},{"reply":"fresh"},
        {"press":"save"},{"reply":"denied","status":403},{"reply":"after-failure"},{"press":"save"},{"reply":"again"},{"reply":"last"}]);
    for step in steps.as_array().unwrap() {
        if let Some(id) = step["press"].as_str() {
            let Answered::Node(Some(node)) = e.sync(Question::Find { test_id: id.into() }).unwrap()
            else {
                panic!("button")
            };
            assert_eq!(e.post(Event::Press { node }), Verdict::Queued);
            assert_eq!(e.run(), Verdict::Accepted);
        } else {
            assert_eq!(work.len(), 1, "one pending source");
            let w = work.remove(0);
            assert_eq!(
                e.deliver(
                    &w.capability,
                    Reply::Response {
                        status: step["status"].as_u64().unwrap_or(200) as u16,
                        headers: vec![],
                        body: json!({"data":{"answer":{"title":step["reply"]}}})
                            .to_string()
                            .into_bytes()
                    }
                ),
                Verdict::Accepted
            );
        }
        let next = e.take_work();
        requests.extend(next.iter().map(request));
        work.extend(next);
        frames.push(texts(&mut e));
    }
    assert!(work.is_empty());
    assert_eq!(requests.len(), 7);
    assert_eq!(frames.len(), 11);
    assert_eq!(frames[3]["saved"], "saved");
    assert_eq!(frames[10]["saved"], "again");
    json!({"requests":requests,"frames":frames,"steps":steps})
}
fn publication(source: &str) -> (exact_op::Envelope, PathBuf, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("app.contract"), source).unwrap();
    std::fs::copy(
        root().join("apps/web-fixture/requests/app.json"),
        dir.path().join("app.json"),
    )
    .unwrap();
    let out = dir.path().join("site");
    let result = exact_static_web::build(&exact_static_web::Build {
        app: dir.path().into(),
        out: out.clone(),
        development: false,
        fragment: None,
    });
    (result, out, dir)
}
fn page(html: &str, steps: &Value) -> Value {
    page_seed(html, steps, None)
}
fn page_seed(html: &str, steps: &Value, mutation: Option<usize>) -> Value {
    page_input(&json!({"html":html,"steps":steps,"mutation":mutation}))
}
fn page_input(input: &Value) -> Value {
    let mut child = std::process::Command::new("bun")
        .arg(root().join("web/tests/sources-page.mjs"))
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.to_string().as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    serde_json::from_slice(&out.stdout).unwrap()
}
fn compare(want: &Value, seen: &Value) -> bool {
    want["requests"] == seen["requests"] && want["frames"] == seen["frames"]
}
fn document_cost(result: &exact_op::Envelope, name: &str) {
    let limits: toml::Value = toml::from_str(include_str!("../ratchets.toml")).unwrap();
    let document = result.result["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["file"] == "index.html")
        .unwrap();
    for key in ["raw", "brotli"] {
        assert!(
            document[key].as_u64().unwrap() <= limits[name][key].as_integer().unwrap() as u64,
            "{key}: {document}"
        );
    }
    println!("REQUESTS_BYTES={name}: {document}");
}
#[test]
fn requests_match_engine() {
    let source = std::env::var("EXACT_REQUESTS_ORIGIN").map_or_else(
        |_| SOURCE.to_owned(),
        |origin| SOURCE.replace("https://requests.example", &origin),
    );
    let want = journey(&source);
    let (result, out, _dir) = publication(&source);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let html = std::fs::read_to_string(out.join("index.html")).unwrap();
    if source == SOURCE {
        document_cost(&result, "requests");
    }
    let seen = page(&html, &want["steps"]);
    assert!(compare(&want, &seen), "want {want}\nseen {seen}");
    if let Some(destination) = std::env::var_os("EXACT_REQUESTS_RECORD") {
        let target = if destination == "1" {
            root().join("web/tests/sources-requests.json")
        } else {
            destination.into()
        };
        std::fs::write(
            target,
            json!({"html":html,"engine":want}).to_string() + "\n",
        )
        .unwrap();
    }
    println!("REQUESTS_MATCH=7 requests, 11 frames");
}
#[test]
fn requests_unused_documents() {
    use sha2::{Digest, Sha256};
    let path = root().join("web/tests/sources-baseline.json");
    let mut all = BTreeMap::new();
    let mut metrics = BTreeMap::new();
    let mut count = 0;
    for (name, app) in [
        ("hello", "apps/hello"),
        ("notes", "apps/notes"),
        ("studio", "apps/studio"),
    ]
    .into_iter()
    .chain(
        [
            "products", "feed", "counter", "draft", "saves", "routes", "tabs", "clock", "expr",
            "nodes", "sources",
        ]
        .map(|n| (n, "")),
    ) {
        let dir = tempfile::tempdir().unwrap();
        let app = if app.is_empty() {
            format!("apps/web-fixture/{name}")
        } else {
            app.into()
        };
        let result = exact_static_web::build(&exact_static_web::Build {
            app: root().join(&app),
            out: dir.path().join("site"),
            development: false,
            fragment: None,
        });
        assert_eq!(result.exit_code, 0, "{name}: {:?}", result.findings);
        for file in result.result["files"].as_array().unwrap() {
            metrics.insert(
                format!("{app}/{}", file["file"].as_str().unwrap()),
                file.clone(),
            );
        }
        fn walk(dir: &Path, base: &Path, files: &mut BTreeMap<String, String>, count: &mut usize) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let p = entry.unwrap().path();
                if p.is_dir() {
                    walk(&p, base, files, count)
                } else {
                    let name = p.strip_prefix(base).unwrap().to_str().unwrap().to_owned();
                    if name.ends_with(".html") {
                        *count += 1;
                    }
                    files.insert(
                        name,
                        format!("{:x}", Sha256::digest(std::fs::read(p).unwrap())),
                    );
                }
            }
        }
        let mut files = BTreeMap::new();
        walk(
            &dir.path().join("site"),
            &dir.path().join("site"),
            &mut files,
            &mut count,
        );
        all.insert(name.to_owned(), files);
    }
    let actual = json!(all);
    if let Some(destination) = std::env::var_os("EXACT_REQUESTS_MAIN_BASELINE") {
        assert_eq!(
            count, 42,
            "the baseline must include every established document"
        );
        std::fs::write(
            std::path::PathBuf::from(&destination).with_extension("bytes.json"),
            serde_json::to_string_pretty(&metrics).unwrap() + "\n",
        )
        .unwrap();
        std::fs::write(
            destination,
            serde_json::to_string_pretty(&actual).unwrap() + "\n",
        )
        .unwrap();
        println!("REQUESTS_MAIN_BASELINE={count} documents");
        return;
    }
    let mut expected: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let spent: Value = serde_json::from_slice(
        &std::fs::read(root().join("web/tests/sources-spent.json")).unwrap(),
    )
    .unwrap();
    let mut changed = 0;
    for (name, files) in expected.as_object_mut().unwrap() {
        let app = if ["hello", "notes", "studio"].contains(&name.as_str()) {
            format!("apps/{name}")
        } else {
            format!("apps/web-fixture/{name}")
        };
        for (file, hash) in files.as_object_mut().unwrap() {
            if let Some(row) = spent.get(format!("{app}/{file}")) {
                *hash = row["after_sha256"].clone();
                changed += 1;
            }
        }
    }
    assert_eq!(changed, 17);
    assert_eq!(actual, expected);
    println!("REQUESTS_UNUSED={} byte-identical documents, {changed} spent-once documents within retained byte ceilings, {count} total",count-changed);
}

#[test]
fn seeded_requests_comparison_refuses_wire_and_status_defects() {
    let want = journey(SOURCE);
    let (result, out, _dir) = publication(SOURCE);
    assert_eq!(result.exit_code, 0);
    let html = std::fs::read_to_string(out.join("index.html")).unwrap();
    for seed in 0..8 {
        assert!(
            !compare(&want, &page_seed(&html, &want["steps"], Some(seed))),
            "seed {seed}"
        );
    }
    println!("REQUESTS_SEEDS=8 refused by request bytes or text frames");
}

#[test]
fn requests_nested_arguments_and_constant_state_match_engine() {
    let source=SOURCE.replace("shape Payload", "shape Nested\n  names: string[]\n  enabled: bool\n\nshape Payload")
        .replace("  zeta: string\n", "  nested: Nested\n  matrix: number[][]\n  maybe: option<Answer[]>\n  zeta: string\n")
        .replace("Payload(zeta=", "Payload(nested=Nested(names=[\"a\", \"b\"], enabled=true), matrix=[[1], [2, 3]], maybe=some([Answer(title=\"constant\")]), zeta=");
    let want = journey(&source);
    let (result, out, _dir) = publication(&source);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    assert!(compare(
        &want,
        &page(
            &std::fs::read_to_string(out.join("index.html")).unwrap(),
            &want["steps"]
        )
    ));
}
#[test]
fn requests_argument_headers_match_engine() {
    let source = SOURCE.replace(
        "header \"X-Schema\" \"one\"",
        "header \"X-Schema\" \"{zeta} {alpha}\"",
    );
    let want = journey(&source);
    let (result, out, _dir) = publication(&source);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    assert!(compare(
        &want,
        &page(
            &std::fs::read_to_string(out.join("index.html")).unwrap(),
            &want["steps"]
        )
    ));
}

#[test]
fn requests_statement_branches_match_engine() {
    let source = include_str!("../../apps/web-fixture/requests/branches.contract");
    let want = journey(source);
    let (result, out, _dir) = publication(source);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    document_cost(&result, "requests_branches");
    let html = std::fs::read_to_string(out.join("index.html")).unwrap();
    assert!(
        compare(&want, &page(&html, &want["steps"])),
        "branch effects and following statements"
    );
    assert_eq!(html.matches("if(s0)").count(), 1);
    assert!(!compare(
        &want,
        &page(&html.replace("if(s0)", "if(!s0)"), &want["steps"])
    ));
}

#[test]
fn requests_index_inside_a_joined_visit_matches_engine() {
    let source = include_str!("../../apps/web-fixture/requests/joined-index.contract");
    let (result, out, _dir) = publication(source);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    document_cost(&result, "requests_index");
    let html = std::fs::read_to_string(out.join("index.html")).unwrap();
    let mut e = boot(source);
    e.open("/").unwrap();
    let work = e.take_work();
    assert_eq!(work.len(), 1);
    let body = r#"[{"id":1,"title":"first"},{"id":2,"title":"second"}]"#;
    assert_eq!(
        e.deliver(
            &work[0].capability,
            Reply::Response {
                status: 200,
                headers: vec![],
                body: body.as_bytes().to_vec()
            }
        ),
        Verdict::Accepted
    );
    let mut expected = BTreeMap::new();
    for id in ["index-1", "index-2"] {
        let Answered::Node(Some(node)) = e.sync(Question::Find { test_id: id.into() }).unwrap()
        else {
            panic!("index row")
        };
        let Answered::Texts(text) = e.sync(Question::Text { node }).unwrap() else {
            panic!("index text")
        };
        expected.insert(id.to_string(), text.join(""));
    }
    let input = |document: &str| json!({"html":document,"steps":[{"reply":"rows"}],"replyBody":body,"ids":["index-1","index-2"]});
    let seen = page_input(&input(&html));
    assert_eq!(seen["frames"][1], json!(expected));
    assert_eq!(html.matches("indices[1]").count(), 1);
    let mutated = page_input(&input(&html.replace("indices[1]", "(indices[1]+1)")));
    assert_ne!(mutated["frames"][1], json!(expected));
}

#[test]
fn requests_resource_record_matches_engine() {
    let source = include_str!("../../apps/web-fixture/requests/resource.contract");
    single_read(source, r#"{"data":{"answer":{"title":"reply"}}}"#);
}
fn single_read(source: &str, body: &str) {
    let mut e = boot(source);
    e.open("/").unwrap();
    let work = e.take_work();
    assert_eq!(work.len(), 1);
    let before = texts(&mut e);
    assert_eq!(
        e.deliver(
            &work[0].capability,
            Reply::Response {
                status: 200,
                headers: vec![],
                body: body.as_bytes().to_vec()
            }
        ),
        Verdict::Accepted
    );
    let after = texts(&mut e);
    let (result, out, _dir) = publication(source);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    if source == include_str!("../../apps/web-fixture/requests/resource.contract") {
        document_cost(&result, "requests_resource");
    }
    let html = std::fs::read_to_string(out.join("index.html")).unwrap();
    let seen = page_input(&json!({"html":html,"steps":[{"reply":"reply"}],"replyBody":body}));
    assert_eq!(seen["requests"], json!([request(&work[0])]));
    assert_eq!(seen["frames"], json!([before, after]));
}

#[test]
fn requests_resource_row_types_and_constant_placeholders_match_engine() {
    use exact_plan::TypeKind;
    let original = include_str!("../../apps/web-fixture/requests/resource.contract");
    let mut accepted = 0;
    for kind in TypeKind::ALL {
        let (ty, present, body) = match kind {
            TypeKind::String => ("string", "(answer + \"\")", json!("reply")),
            TypeKind::Number => (
                "number",
                "(answer == 1.5 ? \"value\" : \"zero\")",
                json!(1.5),
            ),
            TypeKind::Bool => ("bool", "(answer ? \"yes\" : \"no\")", json!(true)),
            TypeKind::Option => (
                "option<Answer>",
                "(match answer { case some(a) => a.title, case none => \"none\" })",
                json!({"title":"reply"}),
            ),
            TypeKind::List => ("Answer[]", "`${answer.length}`", json!([{"title":"reply"}])),
            TypeKind::Record => ("Answer", "answer.title", json!({"title":"reply"})),
            TypeKind::Unit => continue, // The source row table names the missing authored unit field form.
        };
        let source = original
            .replace("as shape Answer", &format!("as shape {ty}"))
            .replace("text answer.title", &format!("text {present}"));
        single_read(&source, &json!({"data":{"answer":body}}).to_string());
        accepted += 1;
    }
    assert_eq!(
        accepted, 6,
        "all authored source type rows must be accepted"
    );
    let source=original.replace("  title: string","  title: string\n  items: number[]\n  label: option<string>")
        .replace("read(draft) as shape Answer","read(draft) as shape Answer else empty(title=\"waiting\", items=[2,3], label=some(\"seed\"))")
        .replace("      text answer.title", "      text `${answer.items.length}` testId=\"draft\"\n      text (match answer.label { case some(s) => s, case none => \"none\" }) testId=\"saved\"\n      text answer.title");
    single_read(
        &source,
        r#"{"data":{"answer":{"title":"reply","items":[1],"label":null}}}"#,
    );
}

#[test]
fn seeded_requests_scalar_failed_turn_is_spent_once() {
    let source = include_str!("../../apps/web-fixture/requests/scalar.contract");
    let (result, out, _dir) = publication(source);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let html = std::fs::read_to_string(out.join("index.html")).unwrap();
    let hook = "scan(true);schedule();release();";
    assert_eq!(html.matches(hook).count(), 1);
    let broken=html.replace(hook,"globalThis.scans=(globalThis.scans||0)+1;if(globalThis.scans>1)throw Error('source scheduling failed');scan(true);schedule();release();");
    let input = |html: &str| json!({"html":html,"steps":[{"reply":"rows"}],"replyBody":"[]"});
    let seen = page_input(&input(&broken));
    assert_eq!(seen["scans"], 2);
    assert_eq!(seen["frames"][1]["failure"], "source scheduling failed");
    let retry = "result==='CommitRefused'?failedTurn(apply)";
    assert_eq!(broken.matches(retry).count(), 1);
    let seen = page_input(&input(&broken.replace(
        retry,
        "result==='CommitRefused'?turn(apply({failure:['error',turn.error.message,'']}))",
    )));
    assert_eq!(seen["scans"], 3);
}

#[test]
fn requests_index_used_only_by_a_joined_handler_matches_engine() {
    let source = include_str!("../../apps/web-fixture/requests/joined-handler-index.contract");
    let mut e = boot(source);
    e.open("/").unwrap();
    let work = e.take_work();
    assert_eq!(work.len(), 1);
    let body = r#"[{"id":1,"title":"first"},{"id":2,"title":"second"}]"#;
    e.deliver(
        &work[0].capability,
        Reply::Response {
            status: 200,
            headers: vec![],
            body: body.as_bytes().to_vec(),
        },
    );
    let Answered::Node(Some(node)) = e
        .sync(Question::Find {
            test_id: "row-2".into(),
        })
        .unwrap()
    else {
        panic!("row")
    };
    e.post(Event::Press { node });
    assert_eq!(e.run(), Verdict::Accepted);
    let Answered::Node(Some(node)) = e
        .sync(Question::Find {
            test_id: "chosen".into(),
        })
        .unwrap()
    else {
        panic!("chosen")
    };
    let Answered::Texts(expected) = e.sync(Question::Text { node }).unwrap() else {
        panic!("text")
    };
    let (result, out, _dir) = publication(source);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let html = std::fs::read_to_string(out.join("index.html")).unwrap();
    let seen = page_input(
        &json!({"html":html,"steps":[{"reply":"rows"},{"press":"row-2"}],"replyBody":body,"ids":["chosen"]}),
    );
    assert_eq!(seen["frames"][2]["chosen"], expected.join(""));
    assert_eq!(html.matches("indices[0]").count(), 1);
    let seeded = page_input(
        &json!({"html":html.replace("indices[0]","(indices[0]+1)"),"steps":[{"reply":"rows"},{"press":"row-2"}],"replyBody":body,"ids":["chosen"]}),
    );
    assert_ne!(seeded["frames"][2]["chosen"], expected.join(""));
}
