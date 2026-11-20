//! Read the resident build record through the exact CLI and the simulator pool.
#[path = "../../../tools/browser/cargo.rs"]
mod tools;

use exact_session::{api::Op, client::Client};
use exact_session_host::Record;
use serde_json::Value;
use std::{fs, path::PathBuf, process::Command, time::Instant};

struct App(PathBuf);
impl Drop for App {
    fn drop(&mut self) {
        let dir = exact_session::default_dir(&self.0).unwrap();
        if exact_session::socket(&dir).exists() {
            exact_session::close(&dir).unwrap();
        }
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
#[ignore = "opens a publication on a pooled simulator and checks the real CLI answer"]
fn why_ios_publication_follows_the_accepted_build() {
    let started = Instant::now();
    let root = exact_apple_tool::root();
    let exact = tools::tool(&root, "exact", &["-p", "exact-cli", "--bins"]);
    let app = App(std::env::temp_dir().join(format!("ex-ios-why-{}", std::process::id())));
    fs::create_dir(&app.0).unwrap();
    fs::write(
        app.0.join("app.json"),
        r#"{"name":"Build","app":{"id":"dev.exact.build","name":"Build"}}"#,
    )
    .unwrap();
    fs::write(
        app.0.join("app.contract"),
        "component App\n  view\n    text \"Build\" testId=\"root\" opacity=0.4 color=\"ink\"\n",
    )
    .unwrap();
    fs::write(
        app.0.join("app.forma"),
        "forma t\n\ntheme\n  ink = #1d4ed8  scheme=fixed\n",
    )
    .unwrap();
    let run = |words: &[&str]| {
        let output = Command::new(&exact)
            .args(words)
            .arg("--json")
            .current_dir(&app.0)
            .output()
            .unwrap();
        serde_json::from_slice::<Value>(&output.stdout).unwrap_or_else(|e| {
            panic!(
                "{words:?}: {e}: {}",
                String::from_utf8_lossy(&output.stderr)
            )
        })
    };
    let ask = |words: &[&str]| {
        let answer = run(words);
        assert_eq!(answer["verdict"], "pass", "{words:?}: {answer}");
        answer["result"].clone()
    };
    let dir = exact_session::default_dir(&app.0).unwrap();
    let why = || ask(&["why", "ios/publication"]);
    let ios_checkpoint = || {
        let client = Client::connect(&dir).unwrap();
        client
            .call(Op::Host {
                host: "ios".into(),
                record: serde_json::json!(Record::Url),
            })
            .unwrap();
        let checkpoint = client.checkpoint();
        assert!(!checkpoint.is_empty(), "the iOS checkpoint is missing");
        checkpoint
    };
    let opened = ask(&["open", "ios", "/"]);
    let first = why();
    let key = &first["why"]["build"]["key"];
    assert!(key.is_string(), "{first}");
    assert_eq!(first["why"]["build"]["publication"]["open_reused"], false);
    ask(&["open", "ios", "/"]);
    assert_eq!(why()["why"]["build"]["publication"]["open_reused"], true);

    ask(&[
        "set-style",
        "ios",
        "root",
        "--property",
        "opacity",
        "--value",
        "0.625",
    ]);
    let before_query = ios_checkpoint();
    let edited = why();
    assert_eq!(
        ios_checkpoint(),
        before_query,
        "the query advanced the iOS host checkpoint"
    );
    let build = &edited["why"]["build"];
    assert_eq!(build["previous_key"], *key);
    assert_ne!(build["key"], *key);
    let steps = build["steps"].as_array().unwrap();
    assert_eq!(
        steps[0]["inputs"][0],
        serde_json::json!({"file": "app.contract", "range": [3, 40, 3, 43]})
    );
    assert_eq!(
        steps
            .iter()
            .map(|step| (
                step["name"].as_str().unwrap(),
                step["status"].as_str().unwrap()
            ))
            .collect::<Vec<_>>(),
        [
            ("hello.plan", "rebuilt"),
            ("libexact_apple_development.a", "reused"),
            ("resident link", "reused"),
            ("bundle assembly", "rebuilt"),
            ("signing", "rebuilt"),
        ]
    );

    let refused = run(&[
        "set-style",
        "ios",
        "absent",
        "--property",
        "opacity",
        "--value",
        "0.8",
    ]);
    assert_ne!(refused["verdict"], "pass", "{refused}");
    assert_eq!(why(), edited);
    ask(&["open", "ios", "/"]);
    let warm = why();
    let warm = &warm["why"]["build"];
    assert_eq!(warm["steps"], build["steps"], "open rewrote the build");
    assert_eq!(warm["previous_key"], build["previous_key"]);
    assert_eq!(warm["key"], build["key"]);
    assert_eq!(warm["publication"]["open_reused"], true);

    ask(&[
        "set-style",
        "ios",
        "root",
        "--property",
        "opacity",
        "--value",
        "0.7",
    ]);
    let second = why();
    let second = &second["why"]["build"];
    assert_eq!(second["previous_key"], build["key"]);
    assert_eq!(
        second["steps"][0]["inputs"][0]["range"],
        serde_json::json!([3, 40, 3, 45]),
        "the range describes the full literal in the source immediately before the second edit"
    );
    let printed = Command::new(&exact)
        .args(["why", "ios/publication"])
        .current_dir(&app.0)
        .output()
        .unwrap();
    let printed_answer = String::from_utf8(printed.stdout).unwrap();
    assert!(printed.status.success(), "{printed_answer}");
    assert!(
        printed_answer.contains("app.contract:3:40-3:45 changed (source before this edit)"),
        "{printed_answer}"
    );
    for selection in [
        "swift flag selection -Osize",
        "rust flag selection ['--cfg',",
    ] {
        assert!(printed_answer.contains(selection), "{printed_answer}");
    }

    ask(&["reopen", "ios", opened["checkpoint"].as_str().unwrap()]);
    let reinstalled = why();
    let reinstalled = &reinstalled["why"]["build"];
    assert_eq!(reinstalled["steps"], first["why"]["build"]["steps"]);
    assert_eq!(reinstalled["key"], *key);
    assert_eq!(reinstalled["publication"]["reinstalled"], true);
    assert_eq!(
        (
            &build["publication"]["open_reused"],
            &reinstalled["publication"]["open_reused"],
        ),
        (&Value::Null, &Value::Bool(false)),
        "a style build gets its own observation and reinstall starts with one replayed open"
    );
    ask(&["open", "ios", "/"]);
    assert_eq!(why()["why"]["build"]["publication"]["open_reused"], true);

    let product = dir.join("ios").join(dir.file_name().unwrap());
    let entries = || {
        fs::read_dir(&product)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect::<std::collections::BTreeSet<_>>()
    };
    let before = entries();
    let plan = product.join("Hello.app/hello.plan");
    let baked = fs::read(&plan).unwrap();
    let applied = ask(&["set-token", "ios", "ink", "--value", "#b91c1c"]);
    assert_eq!(applied["applied"], "kept", "{applied}");
    assert_eq!(entries(), before, "a kept edit created a new product");
    assert_eq!(
        fs::read(&plan).unwrap(),
        baked,
        "a kept edit stamped the plan"
    );
    let live = why();
    let live = &live["why"]["build"];
    assert_eq!(live["steps"], reinstalled["steps"]);
    assert_eq!(live["key"], reinstalled["key"]);
    assert_eq!(
        live["publication"]["plan_replaced_in_place"],
        serde_json::json!({"file": "app.forma", "range": [4, 1, 4, 30]}),
        "the running plan replacement is missing from why"
    );
    let style = ask(&["style", "ios", "root", "--property", "text_color"]);
    assert_eq!(style["value"], "#b91c1cff");

    let applied = ask(&["set-token", "ios", "ink", "--value", "#15803d"]);
    assert_eq!(applied["applied"], "kept", "{applied}");
    let green = why();
    let green = &green["why"]["build"];
    assert_eq!(green["key"], live["key"]);
    assert_eq!(green["steps"], live["steps"]);
    assert_eq!(
        green["publication"]["plan_replaced_in_place"],
        live["publication"]["plan_replaced_in_place"],
        "both edits have the same old source range"
    );
    let red_revision = live["publication"]["live_plan_revision"].as_u64();
    let green_revision = green["publication"]["live_plan_revision"].as_u64();
    assert!(
        matches!((red_revision, green_revision), (Some(red), Some(green)) if red < green),
        "why must distinguish the two live plans: red {red_revision:?}, green {green_revision:?}"
    );
    assert_eq!(entries(), before, "a second kept edit created a product");
    assert_eq!(
        fs::read(&plan).unwrap(),
        baked,
        "a kept edit stamped the plan"
    );
    let style = ask(&["style", "ios", "root", "--property", "text_color"]);
    assert_eq!(style["value"], "#15803dff");

    eprintln!(
        "iOS publication CLI walk: {:.3}s",
        started.elapsed().as_secs_f64()
    );
}
