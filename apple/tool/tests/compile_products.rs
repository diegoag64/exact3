use exact_apple_tool::{build, Result};

macro_rules! product {
    ($app:literal, $reference:literal, $device_release:ident, $device_development:ident,
     $simulator_release:ident, $simulator_development:ident) => {
        product!(@case $device_release, $app, $reference, false, false);
        product!(@case $device_development, $app, $reference, false, true);
        product!(@case $simulator_release, $app, $reference, true, false);
        product!(@case $simulator_development, $app, $reference, true, true);
    };
    (@case $name:ident, $app:literal, $reference:literal, $simulator:literal, $development:literal) => {
        #[test]
        #[ignore = "compiles an iOS product with the Xcode SDK"]
        fn $name() -> Result<()> {
            build::compile_app(
                build::Options {
                    simulator: $simulator,
                    development: $development,
                    reference: $reference,
                },
                $app,
            )
        }
    };
}

product!(
    "hello",
    false,
    hello_device_release,
    hello_device_development,
    hello_simulator_release,
    hello_simulator_development
);
product!(@case notes_device_release, "notes", false, false, false);
product!(@case notes_simulator_release, "notes", false, true, false);
product!(@case notes_simulator_development, "notes", false, true, true);
product!(@case notes_device_development_seed_input, "notes", false, false, true);

#[test]
#[ignore = "compiles Notes with the device SDK and exercises the geometry seed"]
fn notes_device_development() -> Result<()> {
    notes_device_development_seed_input()?;
    #[cfg(target_os = "macos")]
    notes_device_development_refuses_simulator_only_observation();
    Ok(())
}

product!(
    "hello",
    true,
    reference_device_release,
    reference_device_development,
    reference_simulator_release,
    reference_simulator_development
);

macro_rules! fixture {
    ($module:ident, $app:literal) => {
        mod $module {
            use super::*;
            product!(
                $app,
                false,
                device_release,
                device_development,
                simulator_release,
                simulator_development
            );
        }
    };
}

fixture!(apple_alerts, "apple-alerts");
fixture!(apple_appearance, "apple-appearance");
fixture!(apple_fields, "apple-fields");
fixture!(apple_images, "apple-images");
fixture!(apple_list, "apple-list");
fixture!(apple_navigation, "apple-navigation");
fixture!(apple_tabs, "apple-tabs");
fixture!(apple_text, "apple-text");
fixture!(apple_vectors, "apple-vectors");
fixture!(product_tabs, "product-tabs");

#[cfg(target_os = "macos")]
fn notes_device_development_refuses_simulator_only_observation() {
    use std::{env, fs, os::unix::fs::PermissionsExt, process::Command};

    let products = env::var_os("EXACT_HOURLY_PRODUCTS")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| exact_apple_tool::root().join("target/skelios"));
    let tools = products.join(format!("observation-seed-{}", std::process::id()));
    fs::create_dir_all(&tools).unwrap();
    let xcrun = tools.join("xcrun");
    fs::write(
        &xcrun,
        r#"#!/bin/bash
if [[ "$3" != swiftc ]]; then exec /usr/bin/xcrun "$@"; fi
count=0
args=()
for arg; do
    case "$arg" in
        */apple/swift/Observation.swift) ((count+=1));;
        *) args+=("$arg");;
    esac
done
if [[ "$count" != 1 ]]; then echo "expected one Observation.swift argument, got $count" >&2; exit 2; fi
exec /usr/bin/xcrun "${args[@]}"
"#,
    )
    .unwrap();
    fs::set_permissions(&xcrun, fs::Permissions::from_mode(0o755)).unwrap();
    let path = env::var_os("PATH").unwrap();
    let path =
        env::join_paths(std::iter::once(tools.clone()).chain(env::split_paths(&path))).unwrap();
    let result = Command::new(env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "--nocapture",
            "notes_device_development_seed_input",
        ])
        .env("PATH", path)
        .output()
        .unwrap();
    fs::remove_dir_all(tools).unwrap();
    let stdout = String::from_utf8_lossy(&result.stdout);
    let stderr = String::from_utf8_lossy(&result.stderr);
    let diagnostic = stderr.lines().find(|line| {
        line.contains("Comparison.swift") && line.contains("cannot find 'rect' in scope")
    });
    assert!(
        !result.status.success() && diagnostic.is_some(),
        "{stdout}\n{stderr}"
    );
    println!(
        "Omitted Observation.swift seed refused by Comparison.swift: cannot find 'rect' in scope"
    );
}
