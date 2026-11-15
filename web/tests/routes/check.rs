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
#[ignore = "Awaits web.static-required URL binding lowering, route enumeration and emitted routing"]
fn routes_emitted_comparison_awaits_url_lowering() {
    let mut pages = vec![];
    for subject in [generate::NOTES, generate::FIXTURE, generate::GATES] {
        let dir = tempfile::tempdir().unwrap();
        let result = exact_static_web::build(&exact_static_web::Build {
            app: generate::root().join(subject), out: dir.path().join("site"),
            development: true, fragment: None,
        });
        assert_eq!(result.exit_code, 0, "{subject}: {:?}", result.findings);
        let mut p = routes::trace(&generate::case("emitted-cold", subject, "/", json!([]), &[]));
        p["html"] = std::fs::read_to_string(dir.path().join("site/index.html")).unwrap().into();
        pages.push(p);
    }
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), serde_json::to_vec(&pages).unwrap()).unwrap();
    assert!(std::process::Command::new("bun").args(["test", "web/tests/routes/browser.test.mjs", "--test-name-pattern", "routes emitted"])
        .env("EXACT_ROUTES_EMITTED", file.path()).current_dir(generate::root()).status().unwrap().success());
}
#[test]
fn routes_product_dimensions_and_engine_entries() {
    let rows = generate::url_rows();
    let entries = generate::entries();
    assert!(!rows.is_empty());
    for r in &rows {
        assert!(r["urls"].as_array().unwrap().iter().all(|u| entries.iter().any(|s| s == u.as_str().unwrap())));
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
fn routes_spelling_classes_have_fixed_answers() {
    let p = contract::compile_path(&generate::root().join(generate::FIXTURE).join("app.contract")).unwrap();
    for (raw, url) in [
        ("/?q=a+b", "/?q=a%2Bb"),
        ("/?%71=first", "/?q=first"),
        ("/items/a?unread=%ZZ", "/items/a"),
        ("/?q=%c3%a9+", "/?q=%C3%A9%2B"),
    ] {
        assert_eq!(routes::admission(&p, raw)["url"], url);
    }
    assert_eq!(
        exact_engine_host::canonical_url(&p, Some("/items/a?id=other"))
            .unwrap_err()
            .reason,
        exact_location::Reason::Duplicate
    );
    assert_eq!(
        routes::admission(&p, "/items/a?id=other")["url"],
        "/items/a"
    );
    for (raw, reason) in [
        ("/?q", "Syntax"),
        ("/?q=%ZZ", "Escape"),
        ("/?_campaign=1", "UnknownParameter"),
        ("/items/%2e", "Type"),
        ("/items/.", "Type"),
        ("/items/..", "Type"),
        ("/?q=1&%71=2", "Duplicate"),
    ] {
        assert_eq!(
            routes::admission(&p, raw)["refusal"]["reason"],
            reason,
            "{raw}"
        );
    }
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
fn seeded_routes_carriers_refuse_behavior() {
    let result = std::process::Command::new("bun")
        .args(["test", "web/tests/routes-carrier.test.mjs"])
        .current_dir(generate::root())
        .env("EXACT_ROUTES_BINARY", std::env::current_exe().unwrap())
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
}
#[test]
fn routes_check_stays_under_its_line_ceiling() {
    let files = [
        "web/tests/routes/check.rs",
        "web/tests/routes/awaited.rs",
        "web/tests/comparison.mjs",
        "web/tests/routes/browser.test.mjs",
        "web/tests/routes/generate.rs",
        "web/tests/support/routes.rs",
        "web/tests/routes-browser.mjs",
        "web/tests/routes-hostless.mjs",
        "web/tests/routes-carrier.test.mjs",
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
#[ignore = "The carrier product is hourly; emitted publication awaits named lowering"]
fn routes_hourly_hostless_product() {
    use std::io::Write;
    let start = std::time::Instant::now();
    let mut rows = generate::programs();
    for subject in [generate::FIXTURE, generate::NOTES] {
        for entry in generate::entries() {
            rows.push(generate::case("engine-entry", subject, &entry, json!([]), &[]));
        }
    }
    // Keep every single step. Sample pairs and longer sequences with a fixed seed.
    let mut seed = 0x53a9_u64;
    for (index, s) in generate::sequences()
        .into_iter()
        .filter(|s| !s.is_empty())
        .enumerate()
    {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        if s.len() == 1 || seed.is_multiple_of(4096) {
            for timing in ["before-reply", "after-reply", "late-reply"] {
                for status in [200, 503, 0] {
                    let mut steps = s.clone();
                    let reply = json!({"op":"reply","ticket":1,"status":status});
                    if timing == "before-reply" {
                        steps.insert(0, reply);
                    } else if timing == "after-reply" {
                        steps.push(reply);
                    } else {
                        steps.insert(usize::from(!steps.is_empty()), reply);
                    }
                    rows.push(generate::case(
                        &format!("movement/{index}/{timing}/{status}"),
                        generate::FIXTURE,
                        "/items/a",
                        json!(steps),
                        &[],
                    ));
                }
            }
        }
    }
    println!("hostless sample seed 0x53a9: {} coordinates", rows.len());
    let payloads: Vec<_> = rows.iter().map(routes::trace).collect();
    let mut child = std::process::Command::new("bun")
        .arg("web/tests/routes-hostless.mjs")
        .current_dir(generate::root())
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(&serde_json::to_vec(&payloads).unwrap())
        .unwrap();
    assert!(child.wait().unwrap().success());
    println!("hostless product {:?}", start.elapsed());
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
