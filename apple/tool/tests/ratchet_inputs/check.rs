use exact_apple_tool::root;
const INPUT_ROOTS: &[&str] = &[
    "scroll_turn",
    "7Interim5clock",
    "collection_feedback",
    "13advance_steps",
];
fn input_symbols(name: &str) -> String {
    let binary = root().join(format!("target/release/examples/{name}"));
    let output = std::process::Command::new("nm")
        .arg("-j")
        .arg(&binary)
        .output()
        .unwrap_or_else(|e| {
            panic!(
                "read {}: {e}; run the unit's prepare command",
                binary.display()
            )
        });
    assert!(output.status.success(), "nm refused {}", binary.display());
    String::from_utf8(output.stdout).unwrap()
}
fn no_inputs(symbols: &str) -> std::result::Result<(), Vec<&'static str>> {
    let reached: Vec<_> = INPUT_ROOTS
        .iter()
        .copied()
        .filter(|r| symbols.contains(r))
        .collect();
    if reached.is_empty() {
        Ok(())
    } else {
        Err(reached)
    }
}
pub fn check() {
    let core = input_symbols("input-core");
    let used = input_symbols("input-used");
    let missing: Vec<_> = INPUT_ROOTS.iter().filter(|r| !used.contains(**r)).collect();
    assert!(
        missing.is_empty(),
        "used engine lacks roots {missing:?}; update the named roots"
    );
    assert!(
        no_inputs(&used).is_err(),
        "the seeded unconditional input entry must be refused"
    );
    assert_eq!(
        no_inputs(&core),
        Ok(()),
        "hello reaches input code; select inputs at construction"
    );
    let out = root().join("target/input-links");
    std::fs::create_dir_all(&out).unwrap();
    for (app, test_id, name, event, expected) in [
        (
            "apps/hello/app.contract",
            "missing",
            "input-core",
            "scroll",
            "AppRefused",
        ),
        (
            "apps/hello/app.contract",
            "missing",
            "input-core",
            "clock",
            "AppRefused",
        ),
        (
            "apps/notes/app.contract",
            "list",
            "input-used",
            "scroll",
            "AppRefused",
        ),
        (
            "apple/tool/tests/ratchet_inputs/scroll.contract",
            "scroll",
            "input-used",
            "scroll",
            "Accepted",
        ),
        (
            "apps/web-fixture/clock/app.contract",
            "count",
            "input-used",
            "clock",
            "Accepted",
        ),
    ] {
        let plan = contract::compile_path(&root().join(app)).unwrap();
        assert_eq!(
            exact_engine_interim::Interim::required_inputs(&plan.encode()).unwrap(),
            app == "apps/web-fixture/clock/app.contract" || app.ends_with("scroll.contract")
        );
        let delivered = out.join(format!("{name}-{event}.plan"));
        std::fs::write(&delivered, plan.encode()).unwrap();
        let run =
            std::process::Command::new(root().join(format!("target/release/examples/{name}")))
                .arg(delivered)
                .arg(event)
                .arg(test_id)
                .output()
                .unwrap();
        assert!(
            run.status.success(),
            "{app}: {}",
            String::from_utf8_lossy(&run.stderr)
        );
        assert!(
            String::from_utf8_lossy(&run.stdout).starts_with(expected),
            "{app}: {:?}",
            run.stdout
        );
    }
}
