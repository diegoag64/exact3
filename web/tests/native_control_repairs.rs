use exact_static_web::{build, Build};
use std::{fs, path::Path};
fn publish(name: &str, source: &str) {
    for development in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        fs::write(
            temp.path().join("app.json"),
            include_str!("../../apps/hello/app.json"),
        )
        .unwrap();
        fs::write(temp.path().join("app.contract"), source).unwrap();
        let out = temp.path().join("site");
        let result = build(&Build {
            app: temp.path().into(),
            out: out.clone(),
            development,
            fragment: None,
        });
        assert_eq!(result.exit_code, 0, "{name}: {:?}", result.findings);
        if let Some(dest) = std::env::var_os("EXACT_CONTROL_REPAIRS") {
            fs::create_dir_all(&dest).unwrap();
            fs::copy(
                out.join("index.html"),
                Path::new(&dest).join(format!(
                    "{name}-{}.html",
                    if development {
                        "development"
                    } else {
                        "release"
                    }
                )),
            )
            .unwrap();
        }
    }
}
#[test]
fn press_reader_publications() {
    for kind in ["checkbox", "switch"] {
        for reader in ["input", "change"] {
            let role = if kind == "switch" {
                " role=\"switch\""
            } else {
                ""
            };
            publish(&format!("press-{kind}-{reader}"), &format!("component App\n  state on = false\n  state count = 0\n  action setOn(v: bool)\n    on = v\n  action bump\n    count = count + 1\n  view\n    column\n      input type=\"checkbox\"{role} checked=on {reader}=setOn press=bump aria-label=\"Check\"\n      text `${{on}}` testId=\"accepted\"\n      text `${{count}}` testId=\"count\"\n"));
        }
    }
}
#[test]
fn cancel_publications() {
    for kind in ["range", "select"] {
        let (state, handler, node) = if kind == "range" {
            ("state value = 2", "action edit(v: number)\n    value = v > 6 ? 6 : v", "input type=\"range\" value=value min=0 max=10 step=0.5 input=edit aria-label=\"Control\"")
        } else {
            ("state value = \"b\"", "action edit(v: string)\n    value = \"a\"", "select value=value input=edit aria-label=\"Control\"\n        option \"Alpha\" value=\"a\"\n        option \"Beta\" value=\"b\"\n        option \"Gamma\" value=\"c\"")
        };
        publish(&format!("cancel-{kind}"), &format!("component App\n  {state}\n  {handler}\n  view\n    column\n      {node}\n      text `${{value}}` testId=\"accepted\"\n"));
        for n in [8, 64] {
            let siblings =
                "      input type=\"checkbox\" checked=true aria-label=\"Constant\"\n".repeat(n);
            publish(&format!("cancel-{kind}-{n}"), &format!("component App\n  {state}\n  {handler}\n  view\n    column\n      {node}\n      text `${{value}}` testId=\"accepted\"\n{siblings}"));
        }
    }
}
#[test]
fn refused_text_publication() {
    let source = "component App\n  state draft = \"Initial\"\n  state divisor = 0\n  state number = 1\n  state on = false\n  action edit(v: string)\n    draft = v\n    number = 1 / divisor\n  action toggle(v: bool)\n    on = v\n  view\n    column\n      input value=draft input=edit aria-label=\"Draft\"\n      input type=\"checkbox\" checked=on input=toggle aria-label=\"Check\"\n      text draft testId=\"accepted\"\n";
    publish("refused-text", source);
    publish(
        "refused-text-no-reader",
        &source.replace(" checked=on input=toggle", " checked=on"),
    );
    for n in [8, 64] {
        let siblings =
            "      input type=\"checkbox\" checked=true aria-label=\"Constant\"\n".repeat(n);
        publish(&format!("refused-text-{n}"), &format!("{source}{siblings}"));
    }
}
#[test]
fn rebuilt_constant_select_publications() {
    for choice in ["b", "missing"] {
        let source = format!("component App\n  state key = 0\n  action rebuild\n    key = key + 1\n  view\n    column\n      for i in [0,1] key=(i + key * 2)\n        select value=\"{choice}\" aria-label=\"Choice\"\n          option \"Alpha\" value=\"a\"\n          option \"Beta\" value=\"b\"\n      button press=rebuild\n        text \"Rebuild\"\n");
        publish(&format!("constant-{choice}"), &source);
    }
}
#[test]
fn default_step_and_decimal_publications() {
    let source = "component App\n  state amount = 2.5\n  action edit(v: number)\n    amount = v\n  view\n    column\n      input type=\"range\" value=amount input=edit aria-label=\"Amount\"\n      text `${amount}` testId=\"accepted\"\n";
    publish("range-default-step", source);
    publish(
        "range-default-step-rebuilt",
        &source.replace("amount = 2.5", "amount = 4"),
    );
    publish("range-decimal", "component App\n  state amount = 0.84\n  action edit(v: number)\n    amount = v\n  view\n    column\n      input type=\"range\" value=amount min=0 max=1 step=0.01 input=edit aria-label=\"Amount\"\n      text `${amount}` testId=\"accepted\"\n");
}
#[test]
fn flat_control_publications() {
    for n in [0, 8, 64] {
        let siblings = "      input type=\"checkbox\" checked=true aria-label=\"Constant\" testId=\"retained\"\n".repeat(n);
        publish(&format!("flat-{n}"), &format!("component App\n  state on = false\n  action reject(v: bool)\n    on = false\n  view\n    column\n      input type=\"checkbox\" checked=on input=reject aria-label=\"Check\"\n{siblings}"));
        let accepted = format!("component App\n  state on = false\n  action accept(v: bool)\n    on = v\n  view\n    column\n      input type=\"checkbox\" checked=on input=accept aria-label=\"Check\"\n{siblings}");
        publish(&format!("flat-accepted-{n}"), &accepted);
        publish(
            &format!("flat-rebuilt-{n}"),
            &accepted.replace("state on = false", "state on = true"),
        );
    }
    publish(
        "one-checkbox",
        include_str!("fixtures/one-checkbox.contract"),
    );
}

#[test]
fn range_sanitization_reference() {
    use exact_kernel::Range;
    let default = Range {
        min: 0.0,
        max: 100.0,
        step: Some(1.0),
    };
    let decimal = Range {
        min: -1.0,
        max: 1.0,
        step: Some(0.01),
    };
    let fine = Range {
        min: -1.0,
        max: 1.0,
        step: Some(0.0000000001),
    };
    let any = Range { step: None, ..fine };
    let expected = serde_json::json!({
        "default": [default.sanitize(2.5), default.sanitize(3.5)],
        "decimal": decimal.sanitize(0.8500000000000001),
                "any": any.sanitize(0.123456789123)
    });
    if let Some(dest) = std::env::var_os("EXACT_CONTROL_REPAIRS") {
        fs::create_dir_all(&dest).unwrap();
        fs::write(
            Path::new(&dest).join("range-oracle.json"),
            expected.to_string(),
        )
        .unwrap();
    }
}
