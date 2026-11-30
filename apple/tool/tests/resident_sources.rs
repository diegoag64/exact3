use exact_apple_tool::{build::resident::Resident, root};

#[test]
fn resident_accepts_hello_and_notes() {
    let mut failures = Vec::new();
    for app in ["hello", "notes"] {
        if let Err(error) = Resident::check("source-check", &root().join("apps").join(app)) {
            failures.push(format!("{app}: {error}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
#[ignore = "links release products and compares a saved baseline from this tree"]
fn resident_release_products_are_byte_identical() {
    use exact_apple_tool::build::{self, Options};
    let baseline = root().join("target/resident-release-before");
    assert!(
        baseline.is_dir(),
        "capture the pre-change hello and notes release bundles first"
    );
    let options = Options {
        simulator: false,
        development: false,
        reference: false,
    };
    for app in ["hello", "notes"] {
        let product = build::build_app(options, app).unwrap();
        let before = baseline.join(format!("{app}.app"));
        let files: Vec<_> = std::fs::read_dir(&product.bundle)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(files.len(), std::fs::read_dir(&before).unwrap().count());
        for name in files {
            assert!(
                std::fs::read(product.bundle.join(&name)).unwrap()
                    == std::fs::read(before.join(&name)).unwrap(),
                "{app}: {name:?} differs from the saved release product"
            );
        }
        eprintln!(
            "{app}: byte-identical; executable {}, bundle {} bytes",
            product.executable_bytes, product.bundle_bytes
        );
    }
}

#[test]
#[ignore = "builds the simulator development host and stamps three app bundles"]
fn prebuilt_apps_share_code_and_refresh_their_plan() {
    use exact_apple_tool::build;
    let out = root().join(format!("target/prebuilt-acceptance-{}", std::process::id()));
    std::fs::create_dir_all(&out).unwrap();
    build::prebuild_resident().unwrap();
    let mut code = None;
    let mut identifiers = std::collections::BTreeSet::new();
    for app in ["hello", "notes"] {
        let resident =
            Resident::launch("prebuilt", &out.join(app), &root().join("apps").join(app)).unwrap();
        let bytes = unsigned_code(&resident.executable, &out);
        if let Some(expected) = &code {
            assert!(
                &bytes == expected,
                "per-app development compilation changes the host executable"
            );
        }
        code = Some(bytes);
        assert!(identifiers.insert(resident.identifier.clone()));
        let (plan, _) =
            contract::compile_path_mapped(&root().join(format!("apps/{app}/app.contract")))
                .unwrap();
        assert_eq!(
            std::fs::read(resident.bundle.join("hello.plan")).unwrap(),
            plan.encode()
        );
    }
    let outside = out.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::copy(root().join("apps/hello/app.json"), outside.join("app.json")).unwrap();
    for text in ["First outside plan", "Edited outside plan"] {
        std::fs::write(
            outside.join("app.contract"),
            format!("component Outside\n  view\n    text \"{text}\"\n"),
        )
        .unwrap();
        let resident =
            Resident::launch("prebuilt", &out.join("external-product"), &outside).unwrap();
        assert!(
            unsigned_code(&resident.executable, &out) == *code.as_ref().unwrap(),
            "the external app changes host code"
        );
        let (plan, _) = contract::compile_path_mapped(&outside.join("app.contract")).unwrap();
        assert_eq!(
            std::fs::read(resident.bundle.join("hello.plan")).unwrap(),
            plan.encode()
        );
    }
    std::fs::remove_dir_all(out).unwrap();
}

fn unsigned_code(executable: &std::path::Path, out: &std::path::Path) -> Vec<u8> {
    let unsigned = out.join("unsigned-host");
    std::fs::copy(executable, &unsigned).unwrap();
    exact_apple_tool::run(
        "/usr/bin/codesign",
        &["--remove-signature".into(), unsigned.display().to_string()],
    )
    .unwrap();
    std::fs::read(unsigned).unwrap()
}

#[test]
fn resident_names_app_owned_swift_before_building() {
    let out = root().join(format!(
        "target/prebuilt-swift-refusal-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(
        out.join("app.contract"),
        "component App\n  view\n    text \"native\"\n",
    )
    .unwrap();
    std::fs::write(out.join("App.swift"), "import UIKit\n").unwrap();
    let error = Resident::check("swift-check", &out)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("app-owned Swift `App.swift`")
            && error.contains("native development extension"),
        "{error}"
    );
    std::fs::remove_dir_all(out).unwrap();
}

#[test]
#[ignore = "stamps and launches the resident iOS host in interactive mode on an available simulator"]
fn resident_interactive_launches_and_presents() {
    use exact_apple_tool::{build, interactive, simulator};
    build::prebuild_resident().unwrap();
    let out = root().join(format!(
        "target/prebuilt-interactive-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&out);
    let publication =
        Resident::launch("dev-interactive", &out, &root().join("apps/hello")).unwrap();
    let sims = interactive::list_available().unwrap();
    let empty = std::collections::BTreeSet::new();
    let sim = match interactive::select_simulator(&sims, None, &empty, None) {
        interactive::Selection::Chosen { device, .. } => device,
        interactive::Selection::Ambiguous(mut list) => list.remove(0),
        interactive::Selection::NotFound(msg) => panic!("no simulator available: {msg}"),
    };
    std::env::set_var("EXACT_SHOW_SIMULATOR", "0");
    interactive::boot_and_raise(&sim).unwrap();
    let pid = interactive::launch_interactive(&sim, &publication, "exact3:///")
        .unwrap()
        .expect("simctl launch returned a PID");
    std::thread::sleep(std::time::Duration::from_millis(800));
    let alive = std::process::Command::new("/bin/kill")
        .args(["-0", &pid.to_string()])
        .status()
        .is_ok_and(|s| s.success());
    let _ = simulator::simctl(&["terminate", &sim.udid, &publication.identifier]);
    drop(publication);
    let _ = std::fs::remove_dir_all(&out);
    assert!(alive, "interactive resident process {pid} exited early");
}

#[path = "resident/stages.rs"]
mod stages;
