use super::*;
use std::{collections::BTreeMap, ffi::OsString};

const MSL: &str =
    "#include <metal_stdlib>\nusing namespace metal;\nfragment float4 f() { return float4(1); }\n";

fn host(args: &[&str]) -> OsString {
    let out = Command::new("xcrun").args(args).output().unwrap();
    assert!(out.status.success(), "{args:?}");
    String::from_utf8(out.stdout).unwrap().trim().into()
}

/// The libraries the toolchain route compiles with `vars`.
fn through(vars: &[(&str, OsString)]) -> Result<Vec<Vec<u8>>, String> {
    let vars: BTreeMap<_, _> = vars.iter().cloned().collect();
    let env = move |key: &str| vars.get(key).cloned();
    compile_in(
        &[MSL.into()],
        MetalTarget::IosSimulator,
        MetalMathMode::Safe,
        &env,
    )
    .map(|(_, libraries)| libraries)
}

/// The toolchain's own directory with the SDK's root compiles the bytes
/// `xcrun` compiles.
#[test]
#[ignore = "hourly: gpu-ios-simulator"]
fn the_named_toolchain_compiles_what_xcrun_compiles() {
    // The `xcrun` leg reads an empty environment, whatever the caller's holds.
    let (_, by_xcrun) = compile_in(
        &[MSL.into()],
        MetalTarget::IosSimulator,
        MetalMathMode::Safe,
        &|_| None,
    )
    .unwrap();
    let sdk = host(&["--sdk", "iphonesimulator", "--show-sdk-path"]);
    let root = ("EXACT_METAL_SDK_IPHONESIMULATOR", sdk);
    assert!(through(&[tools(), root]).unwrap() == by_xcrun);
}

/// The seed: the toolchain named without its SDK's root, which would compile
/// without the target's SDK, is refused by name before anything runs.
#[test]
#[ignore = "hourly: gpu-ios-simulator"]
fn seeded_the_toolchain_without_its_sdk_root_is_refused() {
    let refusal = through(&[tools()]).unwrap_err();
    assert!(
        refusal.contains("EXACT_METAL_SDK_IPHONESIMULATOR is not"),
        "{refusal}"
    );
}

fn tools() -> (&'static str, OsString) {
    let metal = PathBuf::from(host(&["--sdk", "iphonesimulator", "-f", "metal"]));
    ("EXACT_METAL_TOOLCHAIN", metal.parent().unwrap().into())
}

/// A bake outside the Simulator reads no toolchain from the environment: in a
/// child process whose environment names a toolchain that does not exist, the
/// bake still compiles through `xcrun`. The seed reads the environment as the
/// Simulator's bake does, and that bake is refused.
#[test]
#[ignore = "hourly: gpu-ios-simulator"]
fn a_bake_outside_the_simulator_reads_no_toolchain_from_the_environment() {
    let child = |seed: bool| {
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "compiler::tests::child_bakes_with_the_named_toolchain_absent",
                "--include-ignored",
                "--test-threads=1",
            ])
            .env("EXACT_METAL_TOOLCHAIN", "/nonexistent/metal-toolchain")
            .env(
                "EXACT_BAKE_ROUTE_CHILD",
                if seed { "seed" } else { "route" },
            )
            .output()
            .unwrap()
    };
    let (repaired, seeded) = (child(false), child(true));
    let text = |o: &std::process::Output| String::from_utf8_lossy(&o.stdout).into_owned();
    assert!(
        repaired.status.success() && text(&repaired).contains("1 passed"),
        "{}",
        text(&repaired)
    );
    assert!(
        !seeded.status.success() && text(&seeded).contains("EXACT_METAL_SDK_MACOSX is not"),
        "{}",
        text(&seeded)
    );
}

#[test]
#[ignore = "run by a_bake_outside_the_simulator_reads_no_toolchain_from_the_environment"]
fn child_bakes_with_the_named_toolchain_absent() {
    let seed = match std::env::var("EXACT_BAKE_ROUTE_CHILD").as_deref() {
        Ok("seed") => true,
        Ok(_) => false,
        Err(_) => return,
    };
    let process: Env = &|key| std::env::var_os(key);
    let env = if seed { process } else { ROUTE };
    compile_in(&[MSL.into()], MetalTarget::MacOs, MetalMathMode::Safe, env).unwrap();
}
