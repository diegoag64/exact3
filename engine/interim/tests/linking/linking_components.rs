use super::{archive_main, cargo_at, stripped_bytes, tools, within_clockless_allowance};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::Command,
};

const SOURCE: &str = r#"component App
  view
    column
      Badge(label="A")
      Badge(label="B")

component Badge
  props
    label: string
  view
    text `${label}`
"#;

pub(super) fn check_products(binaries: &BTreeMap<String, PathBuf>, output: &Path, drawing: &Path) {
    let source = output.join("components.contract");
    std::fs::write(&source, SOURCE).unwrap();
    let (plan, map) = contract::compile_path_mapped(&source).unwrap();
    assert_eq!(plan.component_uses.len(), 2);
    let bytes = plan.encode();
    let path = output.join("components.plan");
    let sites = output.join("components.sites");
    std::fs::write(&path, &bytes).unwrap();
    std::fs::write(&sites, map.development_table(&bytes, output).unwrap()).unwrap();
    let result = Command::new(&binaries["core-host"])
        .arg(&path)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        !result.status.success()
            && stderr.contains("component_defs")
            && stderr.contains("missing components link"),
        "{stderr}"
    );
    let result = Command::new(&binaries["all-host"])
        .args([path.as_path(), sites.as_path(), drawing])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    println!("core-host refuses component_defs before opening the plan and all-host publishes it");
}

pub(super) fn refuses_forced_reader(root: &Path, build: &Command, output: &Path, main: u64) {
    let seed = archive_main(root, "HEAD");
    let relative = "runner/src/runner/links.rs";
    let source = std::fs::read_to_string(root.join(relative)).unwrap();
    let selected = "Plan::decode_linked(bytes, self.links.components.map(|link| link.reader))";
    assert_eq!(source.matches(selected).count(), 1);
    std::fs::write(
        seed.path().join(relative),
        source.replace(selected, "Plan::decode(bytes)"),
    )
    .unwrap();
    let binaries = tools::artifacts(
        cargo_at(seed.path(), &seed.path().join("target"), false)
            .args(build.get_args())
            .args(["--example", "core-host"]),
    );
    let binary = &binaries["core-host"];
    assert!(Command::new(binary)
        .arg(output.join("hello.plan"))
        .output()
        .unwrap()
        .status
        .success());
    let bytes = stripped_bytes(binary, &output.join("forced-reader"));
    println!("forced component reader: {bytes} stripped bytes, {main} B control");
    assert!(
        !within_clockless_allowance(main, bytes),
        "the extension reader passed the core byte allowance"
    );
}

#[test]
fn the_selected_and_development_registries_read_component_tables() {
    use exact_engine_interim::Links;
    let plan = contract::compile(SOURCE).unwrap();
    assert_eq!(plan.component_uses.len(), 2);
    for links in [Links::required(&plan), Links::ALL] {
        let selection =
            exact_runner::RunnerSelection::<exact_engine_interim::Declared>::from(links.runner);
        let decoded = selection.decode_plan(&plan.encode()).unwrap();
        assert_eq!(decoded.component_defs, plan.component_defs);
        assert_eq!(decoded.component_uses, plan.component_uses);

        let mut malformed = plan.clone();
        malformed.component_uses[0].args.len = 0;
        assert!(selection
            .decode_plan(&malformed.encode())
            .unwrap_err()
            .to_string()
            .contains("component_uses"));
    }
}
