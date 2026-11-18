#[path = "../../../../tools/browser/cargo.rs"]
mod tools;
use exact_apple_tool::root;
const INPUT_ROOTS: &[&str] = &[
    "scroll_turn",
    "7Interim5clock",
    "collection_feedback",
    "13advance_steps",
];
const IMAGE_ROOTS: &[&str] = &[
    "18exact_scene_images",
    "exact_images_create",
    "exact_images_take",
    "exact_images_snapshot_source",
];
fn input_roots(symbols: &str) -> Vec<&'static str> {
    INPUT_ROOTS
        .iter()
        .copied()
        .filter(|root| symbols.contains(root))
        .collect()
}
fn input_symbols(names: [&str; 3]) -> [String; 3] {
    let binaries = names.map(|name| {
        tools::peer(
            name,
            &[
                "-p",
                "exact-apple-tool",
                "--release",
                "--examples",
                "--config",
                "apple/tool/release.toml",
            ],
        )
    });
    let output = std::process::Command::new("nm")
        // GNU nm drops filename prefixes with -j; -A alone keeps them on both hosts.
        .arg("-A")
        .args(&binaries)
        .output()
        .expect("read host symbols; run the unit's prepare command");
    assert!(output.status.success(), "nm refused the prepared hosts");
    let symbols = String::from_utf8(output.stdout).unwrap();
    binaries.map(|binary| {
        let prefix = format!("{}:", binary.display());
        let rows: Vec<_> = symbols
            .lines()
            .filter_map(|line| line.strip_prefix(&prefix))
            .collect();
        assert!(
            !rows.is_empty(),
            "nm supplied no symbols for {}; retain filename prefixes",
            binary.display()
        );
        rows.join("\n")
    })
}
fn no_inputs(symbols: &str) -> std::result::Result<(), Vec<&'static str>> {
    let reached: Vec<_> = INPUT_ROOTS
        .iter()
        .chain(IMAGE_ROOTS)
        .chain(&["SceneImageView", "ImageLoader"])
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
    let [core, used, images] = input_symbols(["input-core", "input-used", "image-used"]);
    let paid_inputs = input_roots(&images);
    assert!(paid_inputs.is_empty(), "an image-only plan reaches input roots {paid_inputs:?}; select the input-free image constructor");
    // The real input-enabled constructor is the unconditional-reference seed for this policy.
    assert_eq!(
        input_roots(&used),
        INPUT_ROOTS,
        "the input-enabled seed must be refused naming every input root"
    );
    let missing: Vec<_> = IMAGE_ROOTS
        .iter()
        .filter(|r| !images.contains(**r))
        .collect();
    assert!(
        missing.is_empty(),
        "image host lacks roots {missing:?}; update the named roots"
    );
    let refusal = no_inputs(&images).unwrap_err();
    assert!(
        IMAGE_ROOTS.iter().all(|r| refusal.contains(r)),
        "an unconditional image entry must fail naming every image root: {refusal:?}"
    );
    eprintln!("unconditional image roots refused: {refusal:?}");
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
    let image_plan =
        contract::compile_path(&root().join("apple/tool/tests/ratchet_inputs/images.contract"))
            .unwrap();
    let image_file = out.join("images.plan");
    std::fs::write(&image_file, image_plan.encode()).unwrap();
    let image_run = std::process::Command::new(tools::peer(
        "image-used",
        &[
            "-p",
            "exact-apple-tool",
            "--release",
            "--examples",
            "--config",
            "apple/tool/release.toml",
        ],
    ))
    .arg(image_file)
    .output()
    .unwrap();
    assert!(
        image_run.status.success(),
        "{}",
        String::from_utf8_lossy(&image_run.stderr)
    );
    assert!(String::from_utf8_lossy(&image_run.stdout).starts_with("Accepted 1 image rows"));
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
        let run = std::process::Command::new(tools::peer(
            name,
            &[
                "-p",
                "exact-apple-tool",
                "--release",
                "--examples",
                "--config",
                "apple/tool/release.toml",
            ],
        ))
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
