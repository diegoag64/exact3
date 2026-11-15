//! Unsupported build features fail before publishing output.

use super::diagnostics::{diagnostics, App};

/// The TypeScript bake must check ambient APIs before any build can publish a plan.
#[test]
fn typescript_data_is_refused_before_any_build_output_is_written() {
    let app = App::new("typescript-unsupported");
    app.write(
        "app.contract",
        include_str!("../fixtures/typescript-unsupported/app.contract"),
    );
    app.write(
        "app.ts",
        include_str!("../fixtures/typescript-unsupported/app.ts"),
    );
    app.write("app.contract.d.ts", "existing declarations\n");
    for args in [
        vec!["app.contract", "--json", "-o", "out.plan", "--map"],
        vec!["app.contract", "--json", "--errors-only"],
        vec!["app.contract", "--json", "--stdin"],
        vec![
            "app.contract",
            "--json",
            "--entry",
            "widget",
            "-o",
            "out.plan",
        ],
    ] {
        let errors = diagnostics(&app.run(&args), 1);
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert_eq!(errors[0]["id"], "contract-typescript-unsupported");
        assert_eq!(errors[0]["severity"], "error");
        assert!(errors[0]["message"]
            .as_str()
            .unwrap()
            .contains("Rust data or declared sources"));
        assert_eq!(
            errors[0]["file"],
            std::path::Path::new(".").join("app.ts").to_str().unwrap()
        );
        assert!(!app.0.join("out.plan").exists());
        assert!(!app.0.join("out.plan.map.json").exists());
        assert_eq!(
            std::fs::read_to_string(app.0.join("app.contract.d.ts")).unwrap(),
            "existing declarations\n"
        );
    }
    let human = app.run(&["app.contract"]);
    assert_eq!(human.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&human.stderr).contains("[contract-typescript-unsupported]"));
    std::fs::remove_file(app.0.join("app.ts")).unwrap();
    assert!(diagnostics(&app.run(&["app.contract", "--json", "-o", "out.plan"]), 0).is_empty());
    assert!(app.0.join("out.plan").is_file());
}

#[test]
fn a_missing_standard_module_has_a_named_refusal_and_a_fix() {
    let app = App::new("standard-unavailable");
    app.write(
        "app.contract",
        "use Serial from \"@exact/serial\"\ncomponent App\n  view\n    text \"hello\"\n",
    );
    // A declared dependency must not suggest installing an absent standard module.
    for declared in [false, true] {
        if declared {
            app.write(
                "package.json",
                r#"{"dependencies":{"@exact/serial":"workspace:*"}}"#,
            );
        }
        let errors = diagnostics(&app.run(&["app.contract", "--json", "-o", "out.plan"]), 1);
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert_eq!(errors[0]["id"], "contract-use-standard-unavailable");
        let message = errors[0]["message"].as_str().unwrap();
        assert!(
            message.contains("standard module `@exact/serial` is not available in this tree"),
            "{message}"
        );
        assert!(message.contains("remove its import and uses"), "{message}");
        assert!(!app.0.join("out.plan").exists());
    }
}
