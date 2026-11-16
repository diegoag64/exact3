use super::generate;
const TABS: &str = "apps/web-fixture/tabs";
#[test]
fn routes_tabs_admission() {
    let dir = tempfile::tempdir().unwrap();
    let plan = contract::compile_path(&generate::root().join(TABS).join("app.contract")).unwrap();
    assert!(
        plan.slots.iter().any(|s| s.owner.is_some()),
        "draft is instance owned"
    );
    let built = exact_static_web::build(&exact_static_web::Build {
        app: generate::root().join(TABS),
        out: dir.path().join("site"),
        development: true,
        fragment: None,
    });
    let awaited: Vec<String> =
        serde_json::from_str(include_str!("../routes-tabs-awaited.json")).unwrap();
    if !awaited.is_empty() {
        assert_eq!(
            built
                .findings
                .iter()
                .map(|d| d.message.clone())
                .collect::<Vec<_>>(),
            awaited
        );
        assert_ne!(built.exit_code, 0, "a listed refusal must fail");
    } else {
        assert_eq!(built.exit_code, 0, "{:?}", built.findings);
    }
}

#[test]
fn routes_tabs_movements() {
    comparison(false);
}
#[test]
#[ignore = "Chrome routes, focus, seeds and cold entries run hourly"]
fn routes_emitted_comparison_awaits_url_lowering_tabs() {
    comparison(true);
}
fn comparison(browser: bool) {
    use serde_json::json;
    let dir = tempfile::tempdir().unwrap();
    let site = dir.path().join("site");
    let built = exact_static_web::build(&exact_static_web::Build {
        app: generate::root().join(TABS),
        out: site.clone(),
        development: true,
        fragment: None,
    });
    assert_eq!(built.exit_code, 0, "{:?}", built.findings);
    let programs = [
        (
            "stack",
            json!([{"op":"press","id":"push-collection"},{"op":"press","id":"tab-search"},{"op":"press","id":"push-product"},{"op":"press","id":"tab-home"}]),
        ),
        (
            "cross-tab-back",
            json!([{"op":"press","id":"push-product"},{"op":"press","id":"tab-search"},{"op":"back"}]),
        ),
        (
            "retired",
            json!([{"op":"press","id":"push-product"},{"op":"edit","value":"typed"},{"op":"back"},{"op":"forward"}]),
        ),
        (
            "retained-draft",
            json!([{"op":"press","id":"push-product"},{"op":"edit","value":"retained"},{"op":"press","id":"tab-search"},{"op":"press","id":"tab-home"}]),
        ),
        (
            "reload",
            json!([{"op":"press","id":"push-product"},{"op":"edit","value":"fresh"},{"op":"reload"},{"op":"back"}]),
        ),
        (
            "cancel",
            json!([{"op":"press","id":"push-product"},{"op":"back"},{"op":"reply","ticket":1}]),
        ),
        (
            "back-tab",
            json!([{"op":"press","id":"tab-search"},{"op":"press","id":"push-product"},{"op":"back"}]),
        ),
    ];
    let mut pages: Vec<_> = programs
        .iter()
        .map(|(name, steps)| {
            super::routes::trace(&generate::case(name, TABS, "/", steps.clone(), &[]))
        })
        .collect();
    let mut seeds = json!({});
    for (name, changes) in [
        (
            "drops-stack",
            vec![(
                "if(out.tab===raw)tab[1]=tab[1].slice(0,1);",
                "tab[1]=tab[1].slice(0,1);",
            )],
        ),
        (
            "resurrects-state",
            vec![
                ("routeLocals.delete(key);", "void key;"),
                (
                    "else nav=routeMove('go',nav,url);",
                    "else nav=routeShape(state.router);",
                ),
            ],
        ),
        (
            "survives-visit",
            vec![("row.active=null;", "row.active=row.active;")],
        ),
        (
            "wrong-tab",
            vec![(
                "tab:nav.tab,next:nav.next",
                "tab:nav.tabs[0][0],next:nav.next",
            )],
        ),
    ] {
        let mutant = dir.path().join(name);
        std::fs::create_dir(&mutant).unwrap();
        let mut changed = false;
        for file in built.result["files"].as_array().unwrap() {
            let name = file["file"].as_str().unwrap();
            let original = std::fs::read_to_string(site.join(name)).unwrap();
            let mut text = original.clone();
            if name.ends_with(".html") {
                for (from, to) in &changes {
                    text = text.replace(from, to);
                }
            }
            changed |= text != original;
            let to = mutant.join(name);
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            std::fs::write(to, text).unwrap();
        }
        assert!(changed, "{name}");
        seeds[name] = json!(mutant);
    }
    let (plan, title) = super::routes::subject(TABS);
    let destinations = entries();
    let entries: Vec<_> = destinations
        .iter()
        .map(|entry| {
            let p = super::routes::trace_plan(
                &generate::case("cold", TABS, entry, json!([]), &[]),
                plan.clone(),
                title.clone(),
            );
            json!({"url":entry,"frame":p["expected"][0]})
        })
        .collect();
    pages.extend(destinations.iter().map(|entry| {
        super::routes::trace_plan(
            &generate::case(&format!("cold-{entry}"), TABS, entry, json!([]), &[]),
            plan.clone(),
            title.clone(),
        )
    }));
    let a = alphabet();
    let mut state = 1172011u64;
    let history: Vec<_> = if browser {
        (0..64)
            .map(|_| {
                state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
                super::routes::trace_plan(
                    &generate::case(
                        "history",
                        TABS,
                        "/",
                        json!(super::product::word(
                            &a,
                            4,
                            (state >> 33) as usize % a.len().pow(4)
                        )),
                        &[],
                    ),
                    plan.clone(),
                    title.clone(),
                )
            })
            .collect()
    } else {
        vec![]
    };
    let history_out = dir.path().join("history.json");
    let file = dir.path().join("payload.json");
    std::fs::write(&file,serde_json::to_vec(&json!({"subject":TABS,"site":site,"pages":pages,"entries":entries,"history":history,"historyOut":history_out,"seedCases":{"drops-stack":"stack","resurrects-state":"retired","survives-visit":"cancel","wrong-tab":"back-tab"},"seeds":seeds})).unwrap()).unwrap();
    assert!(std::process::Command::new("bun")
        .arg("web/tests/routes-hostless.mjs")
        .arg(&file)
        .current_dir(generate::root())
        .status()
        .unwrap()
        .success());
    if browser {
        assert!(std::process::Command::new("bun")
            .args([
                "test",
                "web/tests/routes/browser.test.mjs",
                "--test-name-pattern",
                "routes emitted"
            ])
            .env("EXACT_ROUTES_EMITTED", &file)
            .current_dir(generate::root())
            .status()
            .unwrap()
            .success());
        let result: serde_json::Value =
            serde_json::from_slice(&std::fs::read(history_out).unwrap()).unwrap();
        assert_eq!(result["failures"], json!([]), "{result}");
        println!("Chrome tabs history: {result}");
    }
}

fn entries() -> Vec<String> {
    let (plan, _) = super::routes::subject(TABS);
    plan.routes
        .iter()
        .map(|r| {
            if r.notfound {
                "/missing".into()
            } else {
                plan.str(r.pattern)
                    .split('/')
                    .map(|s| if s.starts_with(':') { "a" } else { s })
                    .collect::<Vec<_>>()
                    .join("/")
            }
        })
        .collect()
}
fn alphabet() -> Vec<serde_json::Value> {
    use serde_json::json;
    let p = super::routes::trace(&generate::case("controls", TABS, "/", json!([]), &[]));
    p["expected"][0]["plain"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|n| n["press"] == true)
        .map(|n| json!({"op":"press","id":n["id"]}))
        .chain([
            json!({"op":"back"}),
            json!({"op":"forward"}),
            json!({"op":"reload"}),
            json!({"op":"edit","value":"draft"}),
        ])
        .collect()
}
fn product(full: bool) {
    let a = alphabet();
    let mut total = 0;
    let mut frames = 0;
    let destinations = entries();
    for entry in if full {
        destinations.as_slice()
    } else {
        &destinations[..1]
    } {
        // A cold load opens a new session. Its prefix is already checked, and its suffix is
        // a prefix of a length-three word at that cold URL. No state crosses the reset.
        let length = if entry == "/" {
            if full {
                4
            } else {
                2
            }
        } else {
            3
        };
        let words: Vec<_> = (0..a.len().pow(length))
            .map(|i| super::product::word(&a, length as usize, i))
            .collect();
        let r = super::product::run_at(words, if full { 8 } else { 1 }, TABS, entry);
        total += r.runs;
        frames += r.frames;
        assert!(
            r.failures.is_empty(),
            "{entry}: {:?}",
            r.failures.iter().take(12).collect::<Vec<_>>()
        );
    }
    println!("tabs history product: {total} independent segments, {frames} checkpoints");
}
#[test]
fn routes_tabs_history_blocking() {
    product(false);
}
#[test]
#[ignore = "Every length-four tabs history runs hourly, including reload and cold-session suffixes"]
fn routes_history_product_hourly_tabs() {
    product(true);
}

#[test]
fn routes_unchanged_pages() {
    use serde_json::json;
    let dir = tempfile::tempdir().unwrap();
    let mut measured = json!({});
    for app in [
        "apps/hello",
        "apps/notes",
        "apps/web-fixture/products",
        "apps/web-fixture/feed",
    ] {
        let site = dir.path().join(app.replace('/', "-"));
        let r = exact_static_web::build(&exact_static_web::Build {
            app: generate::root().join(app),
            out: site.clone(),
            development: false,
            fragment: None,
        });
        assert_eq!(r.exit_code, 0, "{app}: {:?}", r.findings);
        measured[app] = json!(r
            .artifacts
            .iter()
            .map(|a| (&a.path[site.to_str().unwrap().len() + 1..], &a.revision))
            .collect::<std::collections::BTreeMap<_, _>>());
    }
    if let Ok(path) = std::env::var("EXACT_ROUTES_CAPTURE_BYTES") {
        std::fs::write(path, serde_json::to_vec_pretty(&measured).unwrap()).unwrap();
        return;
    }
    let baseline: serde_json::Value =
        serde_json::from_str(include_str!("../routes-unchanged-bytes.json")).unwrap();
    assert_eq!(
        measured, baseline,
        "all release artifacts remain byte identical"
    );
}
#[test]
fn routes_tabs_script_cost() {
    let dir = tempfile::tempdir().unwrap();
    let site = dir.path().join("site");
    let r = exact_static_web::build(&exact_static_web::Build {
        app: generate::root().join(TABS),
        out: site.clone(),
        development: false,
        fragment: None,
    });
    assert_eq!(r.exit_code, 0, "{:?}", r.findings);
    let html = std::fs::read_to_string(site.join("index.html")).unwrap();
    let script = html
        .split_once("<script>")
        .unwrap()
        .1
        .split_once("</script>")
        .unwrap()
        .0;
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    let mut child=Command::new("bun").args(["-e","import{brotliCompressSync,constants as c}from'node:zlib';console.log(brotliCompressSync(Buffer.from(await Bun.stdin.arrayBuffer()),{params:{[c.BROTLI_PARAM_QUALITY]:11,[c.BROTLI_PARAM_LGWIN]:22}}).length)"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(script.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    let brotli = String::from_utf8(out.stdout)
        .unwrap()
        .trim()
        .parse::<usize>()
        .unwrap();
    let limits: toml::Value = toml::from_str(
        &std::fs::read_to_string(generate::root().join("web/ratchets.toml")).unwrap(),
    )
    .unwrap();
    println!(
        "tabs release script: {} raw, {brotli} Brotli; documents: {}",
        script.len(),
        r.result["files"]
    );
    let ceilings = [
        limits["tabs"]["script"].as_integer().unwrap() as usize,
        limits["tabs"]["script_brotli"].as_integer().unwrap() as usize,
    ];
    let failures = |raw, compressed| {
        [
            ("script", raw, ceilings[0]),
            ("script_brotli", compressed, ceilings[1]),
        ]
        .into_iter()
        .filter_map(|(key, n, limit)| (n > limit).then_some(key))
        .collect::<Vec<_>>()
    };
    assert!(failures(script.len(), brotli).is_empty());
    assert!(failures(0, 0).is_empty());
    let seeded = format!("{script}{}", " ".repeat(ceilings[0] - script.len() + 1));
    assert_eq!(
        failures(seeded.len(), brotli),
        vec!["script"],
        "a shipped byte over the ceiling is refused"
    );
    let source: usize = [
        "routes.rs",
        "route-session.js",
        "route-url.js",
        "route-instances.js",
        "route-dev.js",
    ]
    .iter()
    .map(|p| {
        std::fs::read_to_string(generate::root().join("web/src").join(p))
            .unwrap()
            .lines()
            .count()
    })
    .sum();
    assert!(source <= limits["routes_source"]["lines"].as_integer().unwrap() as usize);
    println!("routes source: {source} lines");
}
#[test]
fn routes_tabs_static_roots_ship_no_script() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    std::fs::create_dir(&app).unwrap();
    std::fs::write(app.join("app.contract"),"routes nav\n  tab home \"/\" render=build\n  tab search \"/search\" render=build\n  tab cart \"/cart\" render=build\ncomponent App\n  view\n    text \"Static\"\n").unwrap();
    std::fs::write(
        app.join("app.json"),
        r#"{"name":"Static","app":{"id":"dev.exact.static","name":"Static"}}"#,
    )
    .unwrap();
    let out = dir.path().join("site");
    let r = exact_static_web::build(&exact_static_web::Build {
        app,
        out: out.clone(),
        development: false,
        fragment: None,
    });
    assert_eq!(r.exit_code, 0, "{:?}", r.findings);
    for name in ["index.html", "search/index.html", "cart/index.html"] {
        assert!(!std::fs::read_to_string(out.join(name))
            .unwrap()
            .contains("<script"));
    }
}
#[test]
fn routes_tabs_named_refusals() {
    let source = std::fs::read_to_string(generate::root().join(TABS).join("app.contract")).unwrap();
    let no_record = source
        .lines()
        .filter(|line| {
            !line.contains("resource product =")
                && !line.contains("pending(product)")
                && !line.contains("failed(product)")
        })
        .collect::<Vec<_>>()
        .join("\n");
    for (name,text,message) in [
        ("without-record",no_record,"Routed state without a record resource needs a general development projection"),
        ("captured-input-mutation",source.replace("  state count = 0","  state count = 0\n  mutation saved as shape Product"),"Routed inputs with captured arguments and mutations need parameter-frame lowering"),
        ("owned-request",source.replace("  state draft = \"\"","  state draft = \"\"\n  resource local = read(\"a\") as shape Product else empty()").replace("  view\n    input", "  view\n    text local.title\n    input"),"only the root, the root file's first component"),
    ] {
        let dir=tempfile::tempdir().unwrap();let app=dir.path().join(name);std::fs::create_dir(&app).unwrap();std::fs::write(app.join("app.contract"),text).unwrap();std::fs::copy(generate::root().join(TABS).join("app.json"),app.join("app.json")).unwrap();
        let r=exact_static_web::build(&exact_static_web::Build{app,out:dir.path().join("site"),development:true,fragment:None});
        assert_ne!(r.exit_code,0,"{name}");assert!(r.findings[0].message.starts_with(message),"{name}: {:?}",r.findings);println!("named refusal: {name}: {message}");
    }
}
#[test]
fn routes_tabs_authored_slot_spelling_is_data() {
    use serde_json::json;
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("literal");
    std::fs::create_dir(&app).unwrap();
    let source = std::fs::read_to_string(generate::root().join(TABS).join("app.contract"))
        .unwrap()
        .replace(
            "text entry.name testId=\"heading\"",
            "text \"s1\" testId=\"heading\"",
        );
    std::fs::write(app.join("app.contract"), source).unwrap();
    std::fs::copy(
        generate::root().join(TABS).join("app.json"),
        app.join("app.json"),
    )
    .unwrap();
    let site = dir.path().join("site");
    let r = exact_static_web::build(&exact_static_web::Build {
        app: app.clone(),
        out: site.clone(),
        development: true,
        fragment: None,
    });
    assert_eq!(r.exit_code, 0, "{:?}", r.findings);
    let p = super::routes::trace(&generate::case(
        "literal",
        app.to_str().unwrap(),
        "/",
        json!([{"op":"press","id":"push-product"},{"op":"edit","value":"literal"}]),
        &[],
    ));
    let file = dir.path().join("payload.json");
    std::fs::write(
        &file,
        serde_json::to_vec(&json!({"site":site,"pages":[p],"seedCases":{}})).unwrap(),
    )
    .unwrap();
    assert!(std::process::Command::new("bun")
        .arg("web/tests/routes-hostless.mjs")
        .arg(file)
        .current_dir(generate::root())
        .status()
        .unwrap()
        .success());
}
