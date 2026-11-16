mod generate;
#[path = "../support/routes.rs"]
mod routes;
use serde_json::{json, Value};
#[path = "awaited.rs"]
mod awaited;
#[test]
fn routes_publication_awaits_named_lowering() {
    let rows: Vec<Value> = serde_json::from_str(include_str!("../routes-awaited.json")).unwrap();
    let results = awaited::observations();
    let failures = awaited::validate(&rows, &results);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
#[test]
#[ignore = "Chrome movement and emitted seed comparison runs hourly"]
fn routes_emitted_comparison_awaits_url_lowering() {
    emitted_comparison(generate::FIXTURE, true);
}
#[test]
#[ignore = "Awaits gate route publication and emitted routing"]
fn routes_gates_emitted_comparison_awaits_url_lowering() {
    emitted_comparison(generate::GATES, true);
}
#[test]
#[ignore = "Chrome notes publication and emitted seeds run hourly"]
fn routes_emitted_comparison_awaits_url_lowering_notes() {
    emitted_comparison(generate::NOTES, true);
}
#[test]
fn routes_hostless_emitted_movements() { emitted_comparison(generate::FIXTURE, false); }
#[test]
fn routes_notes_hostless_emitted() { emitted_comparison(generate::NOTES,false); }
fn emitted_comparison(subject: &str, browser: bool) {
    let dir = tempfile::tempdir().unwrap();
    let result = exact_static_web::build(&exact_static_web::Build {
        app: generate::root().join(subject),
        out: dir.path().join("site"),
        development: true,
        fragment: None,
    });
    assert_eq!(result.exit_code, 0, "{subject}: {:?}", result.findings);
    let mut cases = generate::programs()
        .into_iter()
        .filter(|c| c.subject == subject)
        .collect::<Vec<_>>();
    if subject == generate::FIXTURE {
        for (i, op) in generate::alphabet().into_iter().enumerate() {
            for tail in [json!([]),json!([{"op":"back"},{"op":"forward"}])] {
                let mut steps=vec![op.clone()];steps.extend(tail.as_array().unwrap().clone());
                cases.push(generate::case(&format!("movement-{i}-{}",steps.len()),subject,"/items/a",json!(steps),&[]));
            }
        }
        cases.push(generate::case("double-back",subject,"/",json!([{"op":"push","url":"/items/a"},{"op":"push","url":"/items/b"},{"op":"back"}]),&[]));
        cases.push(generate::case("back-cancel",subject,"/",json!([{"op":"push","url":"/items/a"},{"op":"back"},{"op":"reply","ticket":1}]),&[]));
        cases.push(generate::case("stateless",subject,"/unknown",json!([]),&[]));
        cases.push(generate::case("kept",subject,"/items/a",json!([{"op":"reply","ticket":1},{"op":"push","url":"/items/b"},{"op":"back"}]),&[]));
    }
    let pages: Vec<_> = cases.iter().map(routes::trace).collect();
    let seeds = emitted_seeds(&dir.path().join("site"),dir.path(),subject);
    let seed_cases=if subject==generate::NOTES {json!({"notes-late-save":"notes-save-left","notes-drop-refresh":"notes-slice","notes-back-request":"notes-back-request","notes-wrong-id":"notes-slice"})}else{json!({"late-reply-applied":"return-A-old-first","back-does-not-cancel":"back-cancel","raw-url-entry":"plus","refused-address":"refused-live","double-back":"double-back","stateless-script":"stateless"})};
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(
        file.path(),
        serde_json::to_vec(&json!({"site":dir.path().join("site"),"pages":pages,"seeds":seeds,"seedCases":seed_cases})).unwrap(),
    )
    .unwrap();
    let hostless=std::process::Command::new("bun").arg("web/tests/routes-hostless.mjs").arg(file.path()).current_dir(generate::root()).status().unwrap();
    assert!(hostless.success());
    if browser { assert!(std::process::Command::new("bun")
        .args([
            "test",
            "web/tests/routes/browser.test.mjs",
            "--test-name-pattern",
            "routes emitted"
        ])
        .env("EXACT_ROUTES_EMITTED", file.path())
        .current_dir(generate::root())
        .status()
        .unwrap()
        .success()); }
}
#[test]
fn routes_product_dimensions_and_engine_entries() {
    let rows = generate::url_rows();
    let entries = generate::entries();
    assert!(!rows.is_empty());
    for r in &rows {
        assert!(r["urls"]
            .as_array()
            .unwrap()
            .iter()
            .all(|u| entries.iter().any(|s| s == u.as_str().unwrap())));
        assert!(
            !r["urls"].as_array().unwrap().is_empty()
                || !r["inapplicable"].as_str().unwrap().is_empty()
        );
    }
    let alphabet = generate::alphabet();
    let sequences = generate::sequences();
    assert_eq!(alphabet.len(), 23);
    assert_eq!(sequences.len(), 292561);
    let source = std::fs::read_to_string(generate::root().join("route/src/router.rs")).unwrap();
    let classified = [
        "root", "stack", "top", "depth", "params", "open", "push", "replace", "back", "select",
        "go",
    ];
    for line in source.lines().filter_map(|s| s.strip_prefix("pub fn ")) {
        assert!(
            classified.contains(&line.split('(').next().unwrap().split('<').next().unwrap()),
            "unclassified router operation: {line}"
        );
    }
    let mut refusals = 0;
    for subject in [generate::FIXTURE, generate::NOTES] {
        let plan =
            contract::compile_path(&generate::root().join(subject).join("app.contract")).unwrap();
        for entry in &entries {
            if routes::admission(&plan, entry).get("refusal").is_some() {
                refusals += 1;
            }
        }
    }
    println!("Engine literal rows: {}; runnable tokens: {}; named non-entry tokens: {}; unique URLs: {}; admissions: {}; refusals: {refusals}; operations: {}; sequences up to four: {}",rows.len(),rows.iter().filter(|r|!r["urls"].as_array().unwrap().is_empty()).count(),rows.iter().filter(|r|r["urls"].as_array().unwrap().is_empty()).count(),entries.len(),entries.len()*2,alphabet.len(),sequences.len());
}
#[test]
fn routes_programs_run_against_runner() {
    let mut failures = vec![];
    for c in generate::programs() {
        let p = routes::trace(&c);
        if !p["unavailable"].is_null() {
            failures.push(format!("{}: {}", c.name, p["unavailable"]));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
#[test]
#[ignore = "Carrier payload entry; called with an explicit request"]
fn routes_payload() {
    let r: Value =
        serde_json::from_str(&std::env::var("EXACT_WEB_ROUTES_REQUEST").unwrap()).unwrap();
    let answer = match r.as_str() {
        Some("witnesses") => json!(generate::witnesses()
            .iter()
            .map(routes::trace)
            .collect::<Vec<_>>()),
        Some("programs") => json!(generate::programs()
            .iter()
            .map(routes::trace)
            .collect::<Vec<_>>()),
        Some("inventory") => json!(generate::url_rows()),
        _ => routes::trace(&serde_json::from_value(r).unwrap()),
    };
    println!("ROUTES_JSON={answer}");
}
#[test]
fn routes_check_stays_under_its_line_ceiling() {
    let files = [
        "web/tests/routes/check.rs",
        "web/tests/routes/awaited.rs",
        "web/src/route_tests.rs",
        "web/tests/routes-publication.test.mjs",
        "web/tests/comparison.mjs",
        "web/tests/routes/browser.test.mjs",
        "web/tests/routes/generate.rs",
        "web/tests/support/routes.rs",
        "web/tests/routes-browser.mjs",
        "web/tests/routes-publication.mjs",
        "web/tests/routes-hostless.mjs",
        "apps/web-fixture/routes/app.contract",
        "apps/web-fixture/routes/gates/app.contract",
    ];
    let lines: usize = files
        .iter()
        .map(|p| {
            std::fs::read_to_string(generate::root().join(p))
                .unwrap()
                .lines()
                .count()
        })
        .sum();
    ceiling(lines);
    println!("routes check: {lines}/1400");
}
#[test]
fn seeded_routes_source_rows_cannot_disappear() {
    let text = "fn table(){for url in [\"/?q=first\",\"/?_campaign=1\"] {}}";
    let rows = generate::literals(text);
    let entries = generate::entries();
    let covered = |entries: &[String]| rows.iter().all(|(_, raw)| entries.contains(raw));
    assert!(covered(&entries));
    assert!(!covered(
        &entries
            .into_iter()
            .filter(|s| s != "/?_campaign=1")
            .collect::<Vec<_>>()
    ));
}
#[test]
fn seeded_routes_ceiling_refuses_growth() {
    ceiling(0);
    ceiling(1400);
    assert!(std::panic::catch_unwind(|| ceiling(1401)).is_err());
}
fn ceiling(lines: usize) {
    assert!(lines <= 1400, "routes check: {lines}/1400");
}
#[test]
fn reference_server_refuses_the_seeded_root_fallback() {
    assert!(std::process::Command::new("bun")
        .args(["test", "web/tests/routes-publication.test.mjs", "web/tests/saves-recorder.test.mjs"])
        .current_dir(generate::root())
        .status()
        .unwrap()
        .success());
}
#[test]
fn seeded_url_lowering_compares_every_engine_url_row() {
    use std::{process::{Command,Stdio},io::Write};
    let urls=generate::entries();let mut all_failures=vec![];let mut comparisons=0;let mut seeds=0;
    for subject in [generate::FIXTURE,generate::GATES,generate::NOTES] {
    let plan=contract::compile_path(&generate::root().join(subject).join("app.contract")).unwrap();
    let source=url_lowering_source(&plan);
    let rows=urls.iter().flat_map(|raw|[false,true].map(|external| {
        let result=if external {exact_engine_host::web_entry_url(&plan,raw)}else{exact_engine_host::canonical_url(&plan,Some(raw))};
        json!({"raw":raw,"external":external,"expected":match result {Ok(url)=>json!({"url":url}),Err(e)=>json!({"refusal":{"reason":format!("{:?}",e.reason),"detail":e.detail,"fix":e.fix}})}})
    })).collect::<Vec<_>>();
    fn compare(source: &str, rows: &[serde_json::Value]) -> Vec<serde_json::Value> {
        let mut child=Command::new("bun").args(["-e", "const {isDeepStrictEqual}=await import('node:util');const p=await Bun.stdin.json();const run=new Function(p.source+`;return p=>{try{return {url:routeURL(p.raw,p.external).url}}catch(refusal){return {refusal}}}`)();const failures=p.rows.filter(r=>!isDeepStrictEqual(run(r),r.expected)).map(r=>({...r,actual:run(r)}));console.log(JSON.stringify(failures));"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(
                serde_json::to_string(&json!({"source":source,"rows":rows}))
                    .unwrap()
                    .as_bytes(),
            )
            .unwrap();
        let result = child.wait_with_output().unwrap();
        assert!(result.status.success());
        let failures: Vec<serde_json::Value> = serde_json::from_slice(&result.stdout).unwrap();
        failures
    }
    let failures = compare(&source, &rows);
    let refusals=if plan.query_params.is_empty(){vec![]}else{
    let seeded = source.replace(
        "urlDecode(pair.slice(equal+1))",
        "urlDecode(pair.slice(equal+1).replaceAll('+','%20'))",
    );
    assert_ne!(source, seeded);
    let refusals = compare(&seeded, &rows);
    assert!(
        !refusals.is_empty(),
        "plus seed must fail the same URL comparison"
    );
    refusals
    };
    println!("URL plus seed refused at {} applicable rows", refusals.len());
    comparisons+=rows.len();seeds+=refusals.len();all_failures.extend(failures.into_iter().map(|mut f|{f["subject"]=json!(subject);f}));
    }
    let failures=all_failures;
    std::fs::write(
        generate::root().join("target/webrt-url-failures.json"),
        serde_json::to_vec_pretty(&failures).unwrap(),
    )
    .unwrap();
    println!(
        "{} URL comparisons, {} failures",
        comparisons,
        failures.len()
    );
    println!("URL plus seed refused at {seeds} total rows");
    assert!(
        failures.is_empty(),
        "{}",
        serde_json::to_string_pretty(&failures.iter().take(8).collect::<Vec<_>>()).unwrap()
    );
}
fn url_lowering_source(plan:&exact_plan::Plan)->String {
    let dir=tempfile::tempdir().unwrap();let app=dir.path().join("app");std::fs::create_dir(&app).unwrap();
    let mut source="routes nav\n".to_owned();
    for row in plan.routes.iter().filter(|r|!r.notfound) {
        let mut depth=1;let mut parent=row.parent;
        while let Some(p)=parent {depth+=1;parent=plan.routes[p.0 as usize].parent;}
        source.push_str(&format!("{}{} {}\n","  ".repeat(depth),plan.str(row.name),serde_json::to_string(plan.str(row.pattern)).unwrap()));
    }
    if plan.routes.iter().any(|r|r.notfound){source.push_str("  notfound render=build\n");}
    source.push_str("component UrlShell\n  view\n    column\n      text top(nav).url\n");
    for q in &plan.query_params {source.push_str(&format!("      text searchParam(top(nav), {})\n",serde_json::to_string(plan.str(q.name)).unwrap()));}
    std::fs::write(app.join("app.contract"),source).unwrap();std::fs::write(app.join("app.json"),r#"{"name":"URL check","app":{"id":"dev.exact.urlcheck","name":"URL check"}}"#).unwrap();
    let out=dir.path().join("site");let result=exact_static_web::build(&exact_static_web::Build{app,out:out.clone(),development:false,fragment:None});
    assert_eq!(result.exit_code,0,"{:?}",result.findings);
    let html=std::fs::read_to_string(out.join("index.html")).unwrap();
    html.split_once("const {routeRows").unwrap().1.split_once("let nav;").map(|(source,_)|format!("const {{routeRows{source}")).unwrap()
}
fn emitted_seeds(site: &std::path::Path, root: &std::path::Path,subject:&str) -> Value {
    let rows = if subject==generate::NOTES { vec![
        ("notes-late-save", "if(success)mutation.value=answer.value;", "if(success){mutation.value=answer.value;resources[1].value=answer.value;}"),
        ("notes-drop-refresh", "for(const r of mutation.refresh)forced.add(r);", "for(const r of [])forced.add(r);"),
        ("notes-back-request", "row.active=null;", "row.active=row.active;"),
        ("notes-wrong-id", "paramNames.map(n=>params[n]||'')", "paramNames.map(n=>'1')"),
    ] } else { vec![
        ("stateless-script", "</body>", "<script>0</script></body>"),
        ("late-reply-applied", "if(entry.status!=='Pending')return entry.status;", "if(entry.status==='Consumed')return entry.status;"),
        ("back-does-not-cancel", "row.active=null;", "row.active=row.active;"),
        ("raw-url-entry", "nav=routeMove('open',nav,d.url);", "nav=routeMove('open',nav,d.url);nav.stack.at(-1)[2]=location.pathname+location.search;"),
        ("refused-address", "const d=routeURL(raw),out=", "history.replaceState(history.state,'',raw);const d=routeURL(raw),out="),
        ("double-back", "nav=back?{...nav,stack:nav.stack.slice(0,index+1)}", "nav=back?{...nav,stack:nav.stack.slice(0,Math.max(1,index))}"),
    ] };
    let mut seeds=serde_json::Map::new();
    for (name,from,to) in rows {
        let out=root.join(name);std::fs::create_dir(&out).unwrap();
        let table: Vec<Value>=serde_json::from_slice(&std::fs::read(site.join("routes.json")).unwrap()).unwrap();
        let mut files=table.iter().map(|r|r["document"].as_str().unwrap().to_owned()).collect::<std::collections::BTreeSet<_>>();
        files.extend(["404.html".into(),"routes.json".into()]);let mut changed=false;
        for file in files {let text=std::fs::read_to_string(site.join(&file)).unwrap();let mutant=text.replace(from,to);changed|=text!=mutant;let path=out.join(file);std::fs::create_dir_all(path.parent().unwrap()).unwrap();std::fs::write(path,mutant).unwrap();}
        assert!(changed,"{name} changes the emitted router");seeds.insert(name.into(),json!(out));
    }
    Value::Object(seeds)
}
