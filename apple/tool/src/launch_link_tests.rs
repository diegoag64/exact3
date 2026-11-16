use super::*;
use serde_json::json;

#[test]
fn manifest_launch_link_defaults_and_refuses_wrong_values() {
    for (manifest, expected) in [
        (json!({}), true),
        (json!({"apple": {}}), true),
        (json!({"apple": {"launchLink": true}}), true),
        (json!({"apple": {"launchLink": false}}), false),
    ] {
        assert_eq!(launch_link(&manifest).unwrap(), expected);
    }
    for value in [json!(null), json!("false"), json!(0), json!([]), json!({})] {
        let error = launch_link(&json!({"apple": {"launchLink": value}}))
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("apple.launchLink must be true or false; use false to opt out"),
            "{error}"
        );
    }
    for value in [json!(null), json!(false), json!("off"), json!([])] {
        assert!(launch_link(&json!({"apple": value}))
            .unwrap_err()
            .to_string()
            .contains("apple must be an object"));
    }
    let schema: serde_json::Value =
        serde_json::from_str(include_str!("../../app.schema.json")).unwrap();
    assert_eq!(
        schema["properties"]["apple"]["properties"]["launchLink"]["type"],
        "boolean"
    );
    assert_eq!(
        schema["properties"]["apple"]["properties"]["launchLink"]["default"],
        true
    );
}

#[test]
fn wrong_manifest_value_refuses_before_compilation() {
    let directory = root().join(format!("target/launch-link/invalid-{}", std::process::id()));
    fs::create_dir_all(&directory).unwrap();
    fs::write(directory.join("app.json"), json!({"app": {"id": "org.exact.invalid", "name": "Invalid"}, "apple": {"launchLink": "false"}}).to_string()).unwrap();
    let error = build_app_from(
        Options {
            simulator: true,
            development: false,
            reference: false,
        },
        "hello",
        &directory.join("missing.contract"),
    )
    .unwrap_err();
    fs::remove_dir_all(directory).unwrap();
    assert!(
        error
            .to_string()
            .contains("apple.launchLink must be true or false; use false to opt out"),
        "{error}"
    );
}
