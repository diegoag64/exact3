use super::generate;
use serde_json::json;

#[test]
fn links_publication_has_named_dependency() {
    let dir = tempfile::tempdir().unwrap();
    let result = exact_static_web::build(&exact_static_web::Build {
        app: generate::root().join("apps/web-fixture/routes/links"),
        out: dir.path().join("site"),
        development: false,
        fragment: None,
    });
    assert_eq!(result.exit_code, 1);
    assert_eq!(result.findings[0].message, "Unreachable link /items/%61");
}
#[test]
fn visit_state_publishes() {
    let dir = tempfile::tempdir().unwrap();
    let result = exact_static_web::build(&exact_static_web::Build {
        app: generate::root().join(generate::GATES),
        out: dir.path().join("site"),
        development: false,
        fragment: None,
    });
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
}

#[test]
#[ignore = "Chrome links and browser history state run hourly"]
fn links_browser_acceptance() {
    browser(&[("links", "apps/web-fixture/routes/links")]);
}

#[test]
#[ignore = "Chrome visit entry state runs hourly"]
fn routes_emitted_comparison_awaits_url_lowering_visit_state() {
    browser(&[("state", generate::GATES)]);
}

fn browser(apps: &[(&str, &str)]) {
    let dir = tempfile::tempdir().unwrap();
    let mut sites = json!({});
    for &(name, app) in apps {
        let site = dir.path().join(name);
        let result = exact_static_web::build(&exact_static_web::Build {
            app: generate::root().join(app),
            out: site.clone(),
            development: false,
            fragment: None,
        });
        assert_eq!(result.exit_code, 0, "{app}: {:?}", result.findings);
        if name == "state" {
            let mut seeds = json!({});
            for (seed, from, to) in [
                (
                    "visit-shown-on-another",
                    "restore(entry?.getState()?.visitState||routeInitial);",
                    "void entry;",
                ),
                (
                    "visit-not-restored",
                    "visitState:read()",
                    "visitState:routeInitial",
                ),
                (
                    "unreachable-entry-kept",
                    "target=!traversing&&published&&changed&&(",
                    "target=!traversing&&published&&changed&&(entries[at+1]||",
                ),
            ] {
                let mutant = dir.path().join(seed);
                let mut changed = 0;
                for row in result.result["files"].as_array().unwrap() {
                    let file = row["file"].as_str().unwrap();
                    let original = std::fs::read_to_string(site.join(file)).unwrap();
                    let count = original.matches(from).count();
                    assert!(count <= 1, "{seed}: duplicate mutation anchor in {file}");
                    changed += count;
                    let path = mutant.join(file);
                    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                    std::fs::write(path, original.replace(from, to)).unwrap();
                }
                assert!(changed > 0, "{seed}: absent mutation anchor");
                seeds[seed] = json!(mutant);
            }
            sites["seeds"] = seeds;
        }
        sites[name] = json!(site);
    }
    assert!(std::process::Command::new("bun")
        .args([
            "test",
            "web/tests/routes/browser.test.mjs",
            "--test-name-pattern",
            "routed links and visit state"
        ])
        .env("EXACT_LINKS", sites.to_string())
        .current_dir(generate::root())
        .status()
        .unwrap()
        .success());
}

#[test]
fn routed_state_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let result = exact_static_web::build(&exact_static_web::Build {
        app: generate::root().join(generate::GATES),
        out: dir.path().join("site"),
        development: false,
        fragment: None,
    });
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let html = std::fs::read_to_string(dir.path().join("site/index.html")).unwrap();
    let script = html
        .split_once("<script>")
        .unwrap()
        .1
        .split_once("</script>")
        .unwrap()
        .0;
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut child = Command::new("bun").args(["-e", "import{brotliCompressSync,constants as c}from'node:zlib';console.log(brotliCompressSync(Buffer.from(await Bun.stdin.arrayBuffer()),{params:{[c.BROTLI_PARAM_QUALITY]:11,[c.BROTLI_PARAM_LGWIN]:22}}).length)"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(script.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let script_brotli: usize = String::from_utf8(output.stdout)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let file = result.result["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["file"] == "index.html")
        .unwrap();
    let measured = json!({"raw":file["raw"], "brotli":file["brotli"], "script":script.len(), "script_brotli":script_brotli});
    println!("ROUTED_STATE_BYTES={measured}");
    let limits: toml::Value = toml::from_str(
        &std::fs::read_to_string(generate::root().join("web/ratchets.toml")).unwrap(),
    )
    .unwrap();
    let check = |bytes: &serde_json::Value| {
        bytes
            .as_object()
            .unwrap()
            .iter()
            .filter_map(|(key, value)| {
                let limit = limits["routed_state"][key].as_integer().unwrap() as u64;
                (value.as_u64().unwrap() > limit).then(|| format!("{key}: {value}/{limit}"))
            })
            .collect::<Vec<_>>()
    };
    assert!(
        check(&measured).is_empty(),
        "{}",
        check(&measured).join("\n")
    );
    let limits = json!({"raw": limits["routed_state"]["raw"].as_integer().unwrap(), "brotli": limits["routed_state"]["brotli"].as_integer().unwrap(), "script": limits["routed_state"]["script"].as_integer().unwrap(), "script_brotli": limits["routed_state"]["script_brotli"].as_integer().unwrap()});
    for key in ["raw", "brotli", "script", "script_brotli"] {
        let mut growth = limits.clone();
        growth[key] = json!(limits[key].as_u64().unwrap() + 1);
        assert_eq!(
            check(&growth).len(),
            1,
            "{key}: growth is refused by the acceptance path"
        );
        growth[key] = json!(0);
        assert!(check(&growth).is_empty(), "shrinkage passes");
    }
}

#[test]
#[ignore = "Explicit release-byte capture for the thirteen-app baseline"]
fn routes_capture_release_artifacts() {
    let baseline: serde_json::Value =
        serde_json::from_str(include_str!("../events-baseline.json")).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut hashes = json!({});
    let mut sizes = json!({});
    for app in baseline.as_object().unwrap().keys() {
        let site = dir.path().join(app.replace('/', "-"));
        let result = exact_static_web::build(&exact_static_web::Build {
            app: generate::root().join(app),
            out: site.clone(),
            development: false,
            fragment: None,
        });
        assert_eq!(result.exit_code, 0, "{app}: {:?}", result.findings);
        hashes[app] = json!(result
            .artifacts
            .iter()
            .map(|a| (&a.path[site.to_str().unwrap().len() + 1..], &a.revision))
            .collect::<std::collections::BTreeMap<_, _>>());
        sizes[app] = result.result["files"].clone();
    }
    std::fs::write(
        generate::root().join("target/links1-artifact-hashes.json"),
        serde_json::to_vec_pretty(&hashes).unwrap(),
    )
    .unwrap();
    std::fs::write(
        generate::root().join("target/links1-artifact-sizes.json"),
        serde_json::to_vec_pretty(&sizes).unwrap(),
    )
    .unwrap();
}

#[test]
fn boolean_gate_uses_a_transaction() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    std::fs::create_dir(&app).unwrap();
    std::fs::write(
        app.join("app.contract"),
        include_str!("../../../apps/web-fixture/routes/gates/boolean.contract"),
    )
    .unwrap();
    std::fs::copy(
        generate::root().join(generate::GATES).join("app.json"),
        app.join("app.json"),
    )
    .unwrap();
    let site = dir.path().join("site");
    let result = exact_static_web::build(&exact_static_web::Build {
        app: app.clone(),
        out: site.clone(),
        development: true,
        fragment: None,
    });
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let case = generate::case(
        "boolean gate",
        app.to_str().unwrap(),
        "/items/a",
        json!([{"op":"cancelPrerequisite"}]),
        &[],
    );
    let file = dir.path().join("payload.json");
    std::fs::write(&file,serde_json::to_vec(&json!({"subject":"boolean gate","site":site,"pages":[super::routes::trace(&case)],"seeds":{},"seedCases":{}})).unwrap()).unwrap();
    super::carriers(&file, false);
    let source = std::fs::read_to_string(app.join("app.contract")).unwrap();
    assert_eq!(source.matches("enabled = false").count(), 1);
    std::fs::write(
        app.join("app.contract"),
        source.replace("enabled = false", "refresh item"),
    )
    .unwrap();
    let out = dir.path().join("refused");
    let result = exact_static_web::build(&exact_static_web::Build {
        app,
        out: out.clone(),
        development: false,
        fragment: None,
    });
    assert_eq!(result.exit_code, 1);
    assert_eq!(
        result.findings[0].message,
        "Scalar routed refresh needs transactional action lowering"
    );
    assert!(!out.exists());
}
