use std::path::Path;
use std::process::Command;

#[test]
fn web_js_inlines_source_and_names_the_use_in_a_compiled_component_refusal() {
    let dir =
        std::env::temp_dir().join(format!("exact-web-component-target-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let source = dir.join("app.contract");
    std::fs::write(&source, "component App\n  view\n    column\n      Badge(label=\"a\")\n      Badge(label=\"b\")\ncomponent Badge\n  props\n    label: string\n  view\n    text label\n").unwrap();
    let compiled = contract::compile_path(&source).unwrap();
    assert_eq!(compiled.component_uses.len(), 2);
    let encoded = dir.join("app.plan");
    std::fs::write(&encoded, compiled.encode()).unwrap();

    let mut failures = Vec::new();
    for (mode, flags) in [
        ("release", &[][..]),
        ("development", &["--sites", "--dev-reload"][..]),
    ] {
        let out = dir.join(mode);
        let build = |input: &Path| {
            Command::new(env!("CARGO_BIN_EXE_exact-web-js"))
                .arg("js")
                .arg(input)
                .arg("-o")
                .arg(&out)
                .args(flags)
                .output()
                .unwrap()
        };
        let output = build(&source);
        if !output.status.success() {
            failures.push(format!("{mode} source: {output:?}"));
            continue;
        }
        let plan_bytes = std::fs::read(out.join("app.plan")).unwrap();
        let js = std::fs::read(out.join("app.js")).unwrap();
        let plan = exact_plan::Plan::decode(&plan_bytes).unwrap();
        if !plan.component_defs.is_empty() || plan.nodes.len() != 3 {
            failures.push(format!(
                "{mode}: expected an inline root with two text nodes"
            ));
        }
        let denied = build(&encoded);
        let stderr = String::from_utf8_lossy(&denied.stderr);
        if denied.status.code() != Some(1)
            || !stderr.contains("component `Badge` at component use 0")
            || !stderr.contains("Rebuild for web from Contract source")
            || std::fs::read(out.join("app.js")).unwrap() != js
            || std::fs::read(out.join("app.plan")).unwrap() != plan_bytes
        {
            failures.push(format!("{mode} compiled plan: {denied:?}"));
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn web_js_refuses_the_same_package_use_from_source_and_encoded_plan() {
    let dir = std::env::temp_dir().join(format!("exact-web-module-target-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let result = run(&dir);
    std::fs::remove_dir_all(&dir).unwrap();
    result.unwrap();
}

fn run(dir: &Path) -> Result<(), String> {
    let source = dir.join("app.contract");
    let fixture = contract::root::sdk_root()
        .join("contract/cli/tests/fixtures/standard_modules/local-auth.contract");
    std::fs::copy(fixture, &source).unwrap();
    let (plan, map) = contract::compile_path_all(&source, true).unwrap();
    let bytes = plan.encode();
    let encoded = dir.join("app.plan");
    std::fs::write(&encoded, &bytes).unwrap();
    let map = map.unwrap();
    let sidecar = contract::module_plan_map(&plan, &bytes, &map, false).unwrap();
    std::fs::write(dir.join("app.plan.map.json"), sidecar).unwrap();

    let mut failures = Vec::new();
    for input in [&source, &encoded] {
        let out = dir.join("out");
        let output = Command::new(env!("CARGO_BIN_EXE_exact-web-js"))
            .arg("js")
            .arg(input)
            .arg("-o")
            .arg(&out)
            .arg("--dev-reload")
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        if output.status.code() != Some(1)
            || out.exists()
            || !stderr.contains("app.contract:2:")
            || !stderr.contains("contract-module-target-unsupported")
            || (input == &source) != stderr.contains("use authenticate")
        {
            failures.push(format!("{}: {output:?}\n{stderr}", input.display()));
        }
    }
    let unrelated = dir.join("unrelated.txt");
    std::fs::write(&unrelated, "private-marker\nprivate-marker\n").unwrap();
    let mut edited: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join("app.plan.map.json")).unwrap()).unwrap();
    edited["moduleUses"]["authenticate"][0] = serde_json::json!(unrelated);
    std::fs::write(dir.join("app.plan.map.json"), edited.to_string()).unwrap();
    let result = web(&encoded, &dir.join("out"));
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert_eq!(result.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("unrelated.txt:2:") && !stderr.contains("private-marker"),
        "{stderr}"
    );
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n"))
    }
}

#[test]
fn a_source_error_keeps_the_development_watch_inputs() {
    let dir = std::env::temp_dir().join(format!("exact-web-module-watch-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let source = dir.join("app.contract");
    std::fs::write(
        &source,
        r#"use absent from "./absent.contract"
component App
  view
    text "Watch"
"#,
    )
    .unwrap();
    let out = dir.join("out");
    let result = Command::new(env!("CARGO_BIN_EXE_exact-web-js"))
        .arg("js")
        .arg(source)
        .arg("-o")
        .arg(&out)
        .arg("--dev-reload")
        .output()
        .unwrap();
    let inputs = std::fs::read_to_string(out.join("dev-sources.json"));
    std::fs::remove_dir_all(dir).unwrap();
    assert_eq!(result.status.code(), Some(1));
    assert!(inputs.unwrap().contains("absent.contract"));
}

fn web(input: &Path, out: &Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_exact-web-js"))
        .arg("js")
        .arg(input)
        .arg("-o")
        .arg(out)
        .output()
        .unwrap()
}

#[cfg(unix)]
#[test]
fn encoded_web_admits_only_the_declaration_selected_at_compile() {
    let dir = std::env::temp_dir().join(format!("exact-web-override-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let run = || {
        let source = dir.join("app.contract");
        std::fs::write(
            &source,
            include_str!(
                "../../../contract/cli/tests/fixtures/standard_modules/clipboard.contract"
            ),
        )
        .unwrap();
        let mut declaration: serde_json::Value = serde_json::from_str(include_str!(
            "../../../modules/registry/declarations/clipboard.json"
        ))
        .unwrap();
        let package = declaration["name"].as_str().unwrap().to_owned();
        declaration["targetRefusals"]["web"] = serde_json::json!("Clipboard override refuses web");
        let workspace = dir.join("packages/clipboard");
        std::fs::create_dir_all(&workspace).unwrap();
        std::fs::write(workspace.join("exact.json"), declaration.to_string()).unwrap();
        std::fs::write(
            workspace.join("package.json"),
            serde_json::json!({"name": package, "exports": "./exact.json"}).to_string(),
        )
        .unwrap();
        std::fs::write(
            dir.join("package.json"),
            serde_json::json!({"workspaces": ["packages/*"], "dependencies": { (package.clone()): "workspace:*" }}).to_string(),
        )
        .unwrap();
        let link = dir.join("node_modules").join(package);
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&workspace, &link).unwrap();
        let (plan, map) = contract::compile_path_all(&source, true).unwrap();
        let bytes = plan.encode();
        let encoded = dir.join("app.plan");
        std::fs::write(&encoded, &bytes).unwrap();
        std::fs::write(
            dir.join("app.plan.map.json"),
            contract::module_plan_map(&plan, &bytes, &map.unwrap(), false).unwrap(),
        )
        .unwrap();
        let out = dir.join("out");
        for input in [&source, &encoded] {
            let result = web(input, &out);
            let stderr = String::from_utf8_lossy(&result.stderr);
            assert_eq!(result.status.code(), Some(1), "{stderr}");
            assert!(
                stderr.contains("contract-module-target-unsupported")
                    && stderr.contains("Clipboard override refuses web"),
                "{stderr}"
            );
        }
        std::fs::remove_file(link).unwrap();
        let result = web(&encoded, &out);
        assert_eq!(result.status.code(), Some(1));
        assert!(
            String::from_utf8_lossy(&result.stderr).contains("contract-use-standard-unavailable")
        );
        assert!(!out.exists());
    };
    let result = std::panic::catch_unwind(run);
    std::fs::remove_dir_all(dir).unwrap();
    if let Err(error) = result {
        std::panic::resume_unwind(error);
    }
}
