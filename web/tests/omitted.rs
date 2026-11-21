//! Omitted bindings retain intent without changing their reader's default.
use exact_engine_api::{Answered, Engine, Question};
use exact_engine_interim::Interim;
use exact_style::StyleRead;
use std::{fs, path::Path};

#[allow(dead_code)]
#[path = "support/records.rs"]
mod recorded;

fn root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .into()
}
fn chain(trace: &serde_json::Value) -> Result<(), String> {
    let o = &trace[0]["origin"];
    if o["kind"] != "omitted"
        || o["record"]["token"] != "control.accent"
        || o["record"]["dial"] != "accent"
        || o["record"]["value"] != "inherit"
        || o["default"] != serde_json::json!({"kind":"default","owner":"css"})
    {
        return Err(format!("missing omitted accent chain: {trace}"));
    }
    Ok(())
}
#[test]
fn engine_style_explains_the_starters_omitted_accent() {
    let app = root().join("apps/forma-starter/app.contract");
    let mut engine = Interim::new(&app, 1).unwrap();
    engine.open("/").unwrap();
    let Answered::Node(Some(node)) = engine
        .sync(Question::Find {
            test_id: "starter-primary".into(),
        })
        .unwrap()
    else {
        panic!("mounted primary")
    };
    let trace = serde_json::to_value(engine.style_trace(node, "text_color").unwrap()).unwrap();
    chain(&trace).unwrap();
    let record = &trace[0]["origin"]["record"];
    for (key, expected) in [
        ("applying", "color=\"control.accent\""),
        ("alias", "control.accent = accent"),
        ("declaration", "accent: color = inherit"),
    ] {
        let r = &record[key];
        let source =
            fs::read_to_string(app.parent().unwrap().join(r["file"].as_str().unwrap())).unwrap();
        assert_eq!(
            &source[r["start"].as_u64().unwrap() as usize..r["end"].as_u64().unwrap() as usize],
            expected
        );
    }
    let mut seed = trace.clone();
    seed[0]["origin"] = seed[0]["origin"]["default"].clone();
    assert!(chain(&seed)
        .unwrap_err()
        .starts_with("missing omitted accent chain"));
}
#[test]
fn publication_fixtures_starter() {
    let dest = std::env::var_os("EXACT_OMITTED_PUBLICATIONS").map(std::path::PathBuf::from);
    let temp = tempfile::tempdir().unwrap();
    let dest = dest.as_deref().unwrap_or(temp.path());
    let mut engine = Interim::new(&root().join("apps/forma-starter/app.contract"), 1).unwrap();
    engine.open("/").unwrap();
    let Answered::Node(Some(node)) = engine
        .sync(Question::Find {
            test_id: "starter-primary".into(),
        })
        .unwrap()
    else {
        panic!("mounted primary")
    };
    fs::create_dir_all(dest).unwrap();
    fs::write(
        dest.join("engine.json"),
        serde_json::to_vec(&engine.style_trace(node, "text_color").unwrap()).unwrap(),
    )
    .unwrap();
    for development in [true, false] {
        let out = dest.join(if development {
            "development"
        } else {
            "release"
        });
        let result = exact_static_web::build(&exact_static_web::Build {
            app: root().join("apps/forma-starter"),
            out: out.clone(),
            development,
            fragment: None,
        });
        assert_eq!(result.exit_code, 0, "{:?}", result.findings);
        assert!(fs::read_to_string(out.join("index.html"))
            .unwrap()
            .contains("starter-primary"));
    }
}

#[test]
fn publication_fixtures_inherited() {
    let temp = tempfile::tempdir().unwrap();
    let export = std::env::var_os("EXACT_OMITTED_PUBLICATIONS").map(std::path::PathBuf::from);
    let dest = export.as_deref().unwrap_or(temp.path());
    let app = design_app(include_str!("../../apps/forma-starter/app.forma"));
    let entry = app.path().join("app.contract");
    fs::write(
        &entry,
        "component App\n  view\n    column\n      column color=\"#123456\" testId=\"parent\"\n        text \"Child\" testId=\"child\" color=\"control.accent\"\n      column color=\"#765432\" testId=\"other-parent\"\n        for item in [1] key=item\n          text \"Row\" testId=\"row\" color=\"control.accent\"\n",
    )
    .unwrap();
    let mut traces = Vec::new();
    for (id, value, line) in [("child", "#123456ff", 4), ("row", "#765432ff", 6)] {
        let trace = read_test_style(app.path(), id).unwrap();
        assert_eq!(trace[0]["origin"]["kind"], "inherited", "{trace}");
        assert_eq!(trace[0]["origin"]["node"], trace[1]["node"]);
        assert_eq!(trace[1]["origin"]["kind"], "authored");
        assert_eq!(trace[1]["origin"]["range"]["line"], line);
        assert_eq!(trace[0]["value"], value);
        assert_eq!(trace[1]["value"], value);
        traces.push(trace);
    }
    fs::write(
        dest.join("inherited.json"),
        serde_json::to_vec(&traces).unwrap(),
    )
    .unwrap();
    for (name, development) in [("inherited", true), ("inherited-release", false)] {
        let result = exact_static_web::build(&exact_static_web::Build {
            app: app.path().into(),
            out: dest.join(name),
            development,
            fragment: None,
        });
        assert_eq!(result.exit_code, 0, "{name}: {:?}", result.findings);
    }
    fs::write(app.path().join("app.forma"), TWO_HOP).unwrap();
    for id in ["child", "row"] {
        assert_eq!(
            read_test_style(app.path(), id).unwrap()[0]["origin"]["kind"],
            "inherited"
        );
    }
}

#[test]
fn publication_fixtures_without_omissions() {
    let temp = tempfile::tempdir().unwrap();
    let export = std::env::var_os("EXACT_OMITTED_PUBLICATIONS").map(std::path::PathBuf::from);
    let dest = export.as_deref().unwrap_or(temp.path());
    let mut accepted = 0;
    for count in [8, 64, 512] {
        let input = tempfile::tempdir().unwrap();
        let app = input.path().join("app");
        fs::create_dir(&app).unwrap();
        fs::write(
            app.join("app.json"),
            include_str!("../../apps/hello/app.json"),
        )
        .unwrap();
        let mut source = String::from("component App\n  state shown = false\n  action toggle\n    shown = not shown\n  view\n    column\n      button press=toggle testId=\"toggle\"\n        text \"Toggle\"\n      if shown\n        select value=\"one\" testId=\"child\" aria-label=\"Choice\"\n          option \"One\" value=\"one\"\n");
        for i in 0..count {
            source.push_str(&format!("      text \"Retained {i}\"\n"));
        }
        fs::write(app.join("app.contract"), source).unwrap();
        for (kind, development) in [("plain", true), ("plain-release", false)] {
            let result = exact_static_web::build(&exact_static_web::Build {
                app: app.clone(),
                out: dest.join(format!("{kind}-{count}")),
                development,
                fragment: None,
            });
            assert_eq!(result.exit_code, 0, "{kind}/{count}: {:?}", result.findings);
            accepted += 1;
        }
    }
    assert_eq!(accepted, 6);
}

/// Compare unchanged apps, including their refusals and every published file.
#[test]
fn release_publications_keep_every_byte() {
    use sha2::{Digest, Sha256};
    const ROOT_FIXTURE: &str = "apps/web-fixture";
    const SEED_DOCUMENT: &str = "index.html";
    fn apps(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
        if dir.join("app.json").is_file() && dir.join("app.contract").is_file() {
            out.push(dir.into());
        }
        for e in fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() && p.file_name().unwrap() != ".exact" {
                apps(&p, out);
            }
        }
    }
    fn files(dir: &Path, prefix: &Path, out: &mut std::collections::BTreeMap<String, String>) {
        for e in fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                files(&p, prefix, out);
            } else {
                out.insert(
                    p.strip_prefix(prefix).unwrap().to_string_lossy().into(),
                    format!("{:x}", Sha256::digest(fs::read(&p).unwrap())),
                );
            }
        }
    }
    let expected = std::env::var_os("EXACT_OMITTED_RELEASE_CONTROL").map_or_else(
        || recorded::json("omitted-release"),
        |path| serde_json::from_slice(&fs::read(path).unwrap()).unwrap(),
    );
    let mut inputs = vec![];
    apps(&root().join("apps"), &mut inputs);
    inputs.sort();
    let mut results = std::collections::BTreeMap::new();
    let mut seeds = vec![];
    let mut seeded_unchanged = false;
    let mut accepted = 0;
    for app in &inputs {
        let temp = tempfile::tempdir().unwrap();
        let out = temp.path().join("site");
        let result = exact_static_web::build(&exact_static_web::Build {
            app: app.clone(),
            out: out.clone(),
            development: false,
            fragment: None,
        });
        let mut hashes = std::collections::BTreeMap::new();
        if result.exit_code == 0 {
            accepted += 1;
            files(&out, &out, &mut hashes);
        }
        let names = std::process::Command::new("git")
            .current_dir(root())
            .args(["ls-files", "-z", "--"])
            .arg(app.strip_prefix(root()).unwrap())
            .output()
            .unwrap();
        assert!(names.status.success());
        let mut digest = Sha256::new();
        for name in names.stdout.split(|b| *b == 0).filter(|n| !n.is_empty()) {
            if name == b"apps/web-fixture/bar-readings.toml" {
                continue;
            }
            digest.update(name);
            digest.update([0]);
            digest.update(fs::read(root().join(std::str::from_utf8(name).unwrap())).unwrap());
            digest.update([0]);
        }
        let app_key = app
            .strip_prefix(root())
            .unwrap()
            .to_string_lossy()
            .to_string();
        let row = serde_json::json!({"exit":result.exit_code,"files":hashes,"inputs_sha256":format!("{:x}",digest.finalize())});
        let unchanged = row["inputs_sha256"] == expected[&app_key]["inputs_sha256"];
        let root_fixture = app_key == ROOT_FIXTURE;
        if result.exit_code == 0 && (root_fixture || unchanged && !seeded_unchanged) {
            let document = if root_fixture {
                SEED_DOCUMENT
            } else {
                hashes.keys().next().unwrap()
            };
            let file = out.join(document);
            let mut bytes = fs::read(&file).unwrap();
            bytes.push(b' ');
            fs::write(&file, bytes).unwrap();
            let mut changed = std::collections::BTreeMap::new();
            files(&out, &out, &mut changed);
            let mut seed = row.clone();
            seed["files"] = serde_json::to_value(changed).unwrap();
            seeds.push((app_key.clone(), document.to_string(), seed));
            seeded_unchanged |= unchanged;
        }
        results.insert(app_key, row);
    }
    eprintln!(
        "release publications: accepted {accepted}/{} offered",
        inputs.len()
    );
    assert!(accepted >= 25, "accepted publication floor");
    let actual = serde_json::to_value(results).unwrap();
    if let Some(export) = std::env::var_os("EXACT_OMITTED_RELEASE_EXPORT") {
        fs::write(export, serde_json::to_vec_pretty(&actual).unwrap()).unwrap();
    }
    let mut compared = 0;
    let mut skipped = vec![];
    for (app, row) in actual.as_object().unwrap() {
        match compare_unchanged_release(row, &expected[app])
            .unwrap_or_else(|e| panic!("{app}: {e}"))
        {
            true => compared += usize::from(row["exit"] == 0),
            false => skipped.push(app.as_str()),
        }
    }
    eprintln!(
        "release byte identity: {} skipped apps: {skipped:?}",
        skipped.len()
    );
    eprintln!("release byte identity: {compared} unchanged accepted apps compared");
    assert!(compared >= 25, "unchanged accepted publication coverage");
    assert!(
        seeded_unchanged,
        "an unchanged accepted publication was seeded"
    );
    for (app, document, seed) in seeds {
        let outcome = compare_unchanged_release(&seed, &expected[&app]);
        eprintln!("release byte seed {app}/{document}: {outcome:?}");
        if skipped.contains(&app.as_str()) {
            assert_eq!(outcome, Ok(false));
        } else {
            assert_eq!(outcome, Err("release publication bytes changed"));
        }
    }
}

fn design_app(design: &str) -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    fs::write(
        temp.path().join("app.json"),
        include_str!("../../apps/hello/app.json"),
    )
    .unwrap();
    fs::write(temp.path().join("app.contract"), "component App\n  view\n    button color=\"control.accent\" testId=\"primary\"\n      text \"Action\"\n").unwrap();
    fs::write(temp.path().join("app.forma"), design).unwrap();
    temp
}

const TWO_HOP: &str =
    "forma test\n\ndials\n  accent: color = inherit\n\ntheme\n  brand = accent\n  control.accent = brand\n";

fn shared_style_app(design: &str) -> tempfile::TempDir {
    let app = design_app(design);
    fs::write(
        app.path().join("app.contract"),
        "style Accent\n  color=\"control.accent\"\ncomponent App\n  view\n    column\n      text \"Shared\" class=Accent testId=\"primary\"\n      text \"Override\" class=Accent color=\"#765432\" testId=\"override\"\n",
    )
    .unwrap();
    app
}

fn read_design(design: &str) -> Result<serde_json::Value, String> {
    let app = design_app(design);
    read_test_style(app.path(), "primary")
}

fn read_test_style(app: &Path, id: &str) -> Result<serde_json::Value, String> {
    read_test_style_with_table(app, id, None)
}

fn read_test_style_with_table(
    app: &Path,
    id: &str,
    table: Option<&[u8]>,
) -> Result<serde_json::Value, String> {
    let mut engine = Interim::new(&app.join("app.contract"), 1)?;
    engine.open("/").unwrap();
    let Answered::Node(Some(node)) = engine.sync(Question::Find { test_id: id.into() }).unwrap()
    else {
        panic!("mounted primary")
    };
    let trace = match table {
        Some(bytes) => engine.style_trace_from(node, "text_color", bytes),
        None => engine.style_trace(node, "text_color"),
    }?;
    Ok(serde_json::to_value(trace).unwrap())
}
#[test]
fn two_hop_omitted_alias_is_refused_by_name() {
    let e = read_design(TWO_HOP).unwrap_err();
    assert!(e.contains("dial-provenance.chain"), "{e}");
}
#[test]
fn when_between_inherited_dials_is_refused_by_name() {
    let e = read_design(WHEN).unwrap_err();
    assert!(e.contains("dial-provenance.when"), "{e}");
}
#[test]
fn computed_literal_dial_keeps_the_emitted_token_origin() {
    let t = read_design(COMPUTED_LITERAL).unwrap();
    assert_eq!(t[0]["origin"]["kind"], "token");
    assert_eq!(t[0]["origin"]["name"], "control.accent");
}
#[test]
fn computed_inherited_dial_keeps_its_existing_refusal() {
    let e = read_design("forma test\n\ndials\n  accent: color = inherit\n\ntheme\n  control.accent = color-mix(in srgb, accent 60%, white)\n").unwrap_err();
    assert!(e.contains("forma.inherit-computed"), "{e}");
}

#[test]
fn publication_fixtures_query_work() {
    let temp = tempfile::tempdir().unwrap();
    let export = std::env::var_os("EXACT_OMITTED_PUBLICATIONS").map(std::path::PathBuf::from);
    let dest = export.as_deref().unwrap_or(temp.path());
    let mut accepted = 0;
    for selection in ["static", "live", "routes-scroll"] {
        for kind in ["nodes", "dials"] {
            for count in [8, 64, 512] {
                let app = tempfile::tempdir().unwrap();
                fs::write(
                    app.path().join("app.json"),
                    include_str!("../../apps/hello/app.json"),
                )
                .unwrap();
                let mut source = String::new();
                if selection == "routes-scroll" {
                    source.push_str(
                        "routes nav\n  home \"/\" render=build\n  away \"/away\" render=build\n\n",
                    );
                }
                source.push_str("component App\n");
                if selection != "static" {
                    source
                        .push_str("  state count = 0\n  action increment\n    count = count + 1\n");
                }
                source.push_str(if selection == "routes-scroll" {
                    "  view\n    column height=64 overflow-y=\"scroll\"\n"
                } else {
                    "  view\n    column\n"
                });
                for i in 0..if kind == "nodes" { count } else { 0 } {
                    source.push_str(&format!("      text \"Retained {i}\"\n"));
                }
                source.push_str("      button color=\"control.accent\" testId=\"primary\"");
                if selection != "static" {
                    source.push_str(" press=increment");
                }
                source.push_str("\n        text \"Action\"\n");
                if selection != "static" {
                    source.push_str("      text `${count}` testId=\"count\"\n");
                }
                let mut design = String::from("forma counts\n\ndials\n  accent: color = inherit\n");
                for i in 0..if kind == "dials" { count } else { 0 } {
                    design.push_str(&format!("  spare{i}: color = inherit\n"));
                }
                design.push_str("\ntheme\n  control.accent = accent\n");
                for i in 0..if kind == "dials" { count } else { 0 } {
                    design.push_str(&format!("  extra{i} = spare{i}\n"));
                }
                fs::write(app.path().join("app.contract"), &source).unwrap();
                fs::write(app.path().join("app.forma"), &design).unwrap();
                let out = dest.join(format!("{selection}-{kind}-{count}"));
                let result = exact_static_web::build(&exact_static_web::Build {
                    app: app.path().into(),
                    out,
                    development: true,
                    fragment: None,
                });
                assert_eq!(
                    result.exit_code, 0,
                    "{selection}/{kind}/{count}: {:?}",
                    result.findings
                );
                accepted += 1;
            }
        }
    }
    assert_eq!(accepted, 18, "every generated publication is accepted");
    eprintln!("query law publications: {accepted}/18 offered inputs accepted");
}

const SIMPLE: &str =
    "forma test\n\ndials\n  accent: color = inherit\n\ntheme\n  control.accent = accent\n";
const WHEN: &str = "forma test\n\naxes\n  tone = a | b\n\ndials\n  accent: color = inherit\n  other: color = inherit\n\ntheme\n  control.accent = accent\n    when tone=b: other\n";
const COMPUTED_LITERAL: &str = "forma test\n\ndials\n  accent: color = #245f93\n\ntheme\n  control.accent = color-mix(in srgb, accent 60%, white)\n";

fn named_refusal(app: &Path, id: &str) -> Result<(), String> {
    match read_test_style(app, "primary") {
        Err(refusal) if refusal.split_once(':').map(|(name, _)| name) == Some(id) => Ok(()),
        result => Err(format!("expected {id}, got {result:?}")),
    }
}

#[test]
fn publication_fixtures_named_refusals() {
    for (name, design, id) in [
        ("two-hop", TWO_HOP, "dial-provenance.chain"),
        ("when", WHEN, "dial-provenance.when"),
    ] {
        let app = design_app(design);
        publish_fixture(app.path(), name, true);
        publish_fixture(app.path(), &format!("{name}-release"), false);
        named_refusal(app.path(), id).unwrap();
        let seed = design_app(SIMPLE);
        assert!(
            named_refusal(seed.path(), id)
                .unwrap_err()
                .contains("got Ok"),
            "the supported alias must fail the same refusal assertion"
        );
    }
}

#[test]
fn publication_fixtures_computed_literal() {
    let app = design_app(COMPUTED_LITERAL);
    publish_fixture(app.path(), "computed-literal", true);
    publish_fixture(app.path(), "computed-literal-release", false);
    let trace = read_test_style(app.path(), "primary").unwrap();
    assert_eq!(trace[0]["origin"]["kind"], "token");
    assert_eq!(trace[0]["origin"]["name"], "control.accent");
}

fn publish_fixture(app: &Path, name: &str, development: bool) {
    let temp = tempfile::tempdir().unwrap();
    let export = std::env::var_os("EXACT_OMITTED_PUBLICATIONS").map(std::path::PathBuf::from);
    let dest = export.as_deref().unwrap_or(temp.path());
    let result = exact_static_web::build(&exact_static_web::Build {
        app: app.into(),
        out: dest.join(name),
        development,
        fragment: None,
    });
    assert_eq!(result.exit_code, 0, "{name}: {:?}", result.findings);
}

#[test]
fn publication_fixtures_state_look() {
    for (design, fixture) in [(SIMPLE, "state-look"), (TWO_HOP, "state-look-two-hop")] {
        let app = design_app(design);
        fs::write(
            app.path().join("app.contract"),
            "component App\n  view\n    text testId=\"primary\" \"Hello\"\n      :hover\n        color=\"control.accent\"\n",
        ).unwrap();
        if design == SIMPLE {
            let trace = read_test_style(app.path(), "primary").unwrap();
            chain(&trace).unwrap();
            assert_eq!(trace[0]["origin"]["record"]["applying"]["line"], 5);
            assert_eq!(trace[0]["origin"]["record"]["applying"]["col"], 9);
            publish_fixture(app.path(), "state-look-release", false);

            let (plan, map) = contract::compile_path_mapped_with_omissions(
                &app.path().join("app.contract"),
                false,
            )
            .unwrap();
            let seed = map.selection_table(&plan.encode(), app.path()).unwrap();
            let trace = read_test_style_with_table(app.path(), "primary", Some(&seed)).unwrap();
            assert!(chain(&trace)
                .unwrap_err()
                .contains("missing omitted accent chain"));
        } else {
            named_refusal(app.path(), "dial-provenance.chain").unwrap();
        }
        publish_fixture(app.path(), fixture, true);
    }
}

#[test]
fn publication_fixtures_app_token_wins() {
    let app = design_app(SIMPLE);
    let package = app.path().join("node_modules/control");
    fs::create_dir_all(&package).unwrap();
    fs::write(
        package.join("package.json"),
        r#"{"name":"control","version":"1.0.0","exports":{".":"./index.contract"}}"#,
    )
    .unwrap();
    fs::write(
        package.join("index.contract"),
        "component Label\n  view\n    text \"Package\"\n",
    )
    .unwrap();
    fs::write(
        package.join("control.forma"),
        "forma control\n\ntheme\n  control.accent = #abcdef\n",
    )
    .unwrap();
    fs::write(
        app.path().join("app.contract"),
        "use Label from \"control\"\ncomponent App\n  view\n    column\n      Label()\n      text \"App\" testId=\"primary\" color=\"control.accent\"\n",
    ).unwrap();
    for (name, development) in [("app-token", true), ("app-token-release", false)] {
        publish_fixture(app.path(), name, development);
    }
    let trace = read_test_style(app.path(), "primary").unwrap();
    chain(&trace).unwrap();
    let record = &trace[0]["origin"]["record"];
    assert_eq!(record["alias"]["file"], "app.forma");
    assert_eq!(record["declaration"]["file"], "app.forma");

    fs::rename(
        app.path().join("app.forma"),
        app.path().join("theme.design"),
    )
    .unwrap();
    let config = app.path().join("app.json");
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(&config).unwrap()).unwrap();
    manifest["forma"] = "theme.design".into();
    fs::write(config, serde_json::to_vec(&manifest).unwrap()).unwrap();
    let trace = read_test_style(app.path(), "primary").unwrap();
    chain(&trace).unwrap();
    assert_eq!(
        trace[0]["origin"]["record"]["alias"]["file"],
        "theme.design"
    );

    fs::remove_file(app.path().join("theme.design")).unwrap();
    fs::write(
        app.path().join("app.json"),
        include_str!("../../apps/hello/app.json"),
    )
    .unwrap();
    let seed = read_test_style(app.path(), "primary").unwrap();
    assert_eq!(seed[0]["origin"]["kind"], "token");
    assert_eq!(seed[0]["value"], "#abcdefff");
    assert!(chain(&seed)
        .unwrap_err()
        .contains("missing omitted accent chain"));
}

#[test]
fn shared_style_retains_its_omitted_binding_and_the_winning_override() {
    let app = shared_style_app(include_str!("../../apps/forma-starter/app.forma"));
    let trace = read_test_style(app.path(), "primary").unwrap();
    shared_omission(&trace).unwrap();
    assert_eq!(trace[0]["origin"]["record"]["applying"]["line"], 2);
    chain(&trace).unwrap();
    let trace = read_test_style(app.path(), "override").unwrap();
    assert_eq!(trace[0]["origin"]["kind"], "authored");
    assert_eq!(trace[0]["value"], "#765432ff");

    let (plan, map) =
        contract::compile_path_mapped_with_omissions(&app.path().join("app.contract"), false)
            .unwrap();
    let seed = map.selection_table(&plan.encode(), app.path()).unwrap();
    let trace = read_test_style_with_table(app.path(), "primary", Some(&seed)).unwrap();
    assert_eq!(trace[0]["origin"]["kind"], "default");
    assert_eq!(
        shared_omission(&trace),
        Err("missing shared omitted origin")
    );
}

fn shared_omission(trace: &serde_json::Value) -> Result<(), &'static str> {
    if trace[0]["origin"]["kind"] == "omitted" {
        Ok(())
    } else {
        Err("missing shared omitted origin")
    }
}

#[test]
fn shared_style_refuses_a_two_hop_omitted_alias_by_name() {
    let app = shared_style_app(TWO_HOP);
    let e = read_test_style(app.path(), "primary").unwrap_err();
    assert!(e.contains("dial-provenance.chain"), "{e}");
    assert_eq!(
        read_test_style(app.path(), "override").unwrap()[0]["origin"]["kind"],
        "authored"
    );
}

#[test]
fn publication_fixtures_shared_style() {
    let temp = tempfile::tempdir().unwrap();
    let export = std::env::var_os("EXACT_OMITTED_PUBLICATIONS").map(std::path::PathBuf::from);
    let dest = export.as_deref().unwrap_or(temp.path());
    let design = include_str!("../../apps/forma-starter/app.forma");
    for (name, design, development) in [
        ("shared-style", design, true),
        ("shared-style-release", design, false),
        ("shared-style-two-hop", TWO_HOP, true),
    ] {
        let app = shared_style_app(design);
        let result = exact_static_web::build(&exact_static_web::Build {
            app: app.path().into(),
            out: dest.join(name),
            development,
            fragment: None,
        });
        assert_eq!(result.exit_code, 0, "{name}: {:?}", result.findings);
    }
}

fn compare_unchanged_release(
    actual: &serde_json::Value,
    expected: &serde_json::Value,
) -> Result<bool, &'static str> {
    // Source edits select their own publication checks.
    if actual["inputs_sha256"] != expected["inputs_sha256"] {
        Ok(false)
    } else if actual != expected {
        Err("release publication bytes changed")
    } else {
        Ok(true)
    }
}

#[test]
fn omitted_radius_expansion_is_refused_by_name() {
    let mut engine = Interim::new(&root().join("apps/forma-starter/app.contract"), 1).unwrap();
    engine.open("/").unwrap();
    let Answered::Node(Some(node)) = engine
        .sync(Question::Find {
            test_id: "starter-primary".into(),
        })
        .unwrap()
    else {
        panic!("mounted primary")
    };
    for property in [
        "border_radius_top_left",
        "border_radius_top_right",
        "border_radius_bottom_left",
        "border_radius_bottom_right",
    ] {
        let refusal = engine.style_trace(node, property).unwrap_err();
        assert!(refusal.contains("dial-provenance.kind"), "{refusal}");
    }
}
