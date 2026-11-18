#[path = "../../../tools/browser/cargo.rs"]
mod tools;
use std::{path::Path, process::Command};
fn symbols(path: &Path) -> String {
    let out = Command::new("nm").arg(path).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}
/// What a core construction must not link today.
const ABSENT: &[&str] = &[
    "exact_runner6format",
    "exact_runner8geometry",
    "contract3map",
    "contract5build",
    "contract7compile",
    "compile_path",
    "contract_lower5lower",
    "9SourceMap",
    "contract_syntax5parse",
    "development_sites",
    "read_development_table",
    "unicode_linebreak",
    "MonospaceMeasurer",
    "exact_runner8instance4list",
    // App calls (LLP 1172.005 E20): a plan with no app source links none of them.
    "exact_engine_calls",
    "10AppSources",
];
/// What the copied runner still reaches from every construction. The check requires these to
/// be present, so that the change which removes one fails here and moves it to `ABSENT`.
const AWAITED: &[&str] = &[
    "exact_runner6runner6router",
    "exact_runner8instance10collection",
    "exact_runner6runner8canvas2d",
];
/// A module counts as linked by its code. Drop glue names a type the binary drops (an
/// `Rc<dyn InlineGeometry>` field of a linked value) without linking its module's code.
fn absent(symbols: &str) -> Result<(), Vec<&'static str>> {
    let code = |l: &&str| !l.contains("drop_slow") && !l.contains("drop_in_place");
    let found: Vec<_> = ABSENT
        .iter()
        .copied()
        .filter(|s| symbols.lines().filter(code).any(|l| l.contains(s)))
        .collect();
    if found.is_empty() {
        Ok(())
    } else {
        Err(found)
    }
}
#[test]
fn drop_glue_is_not_linked_code_and_a_module_function_is() {
    let glue = "t __RNvMs6_NtCs6_5alloc2rcINtB5_2RcDNtNtCs1_12exact_runner8geometry14InlineGeometryEL_E9drop_slowCs4_8contract";
    assert_eq!(absent(glue), Ok(()));
    let code = "t __RNvNtCs1_12exact_runner8geometry7measure";
    assert_eq!(
        absent(&format!("{glue}\n{code}")),
        Err(vec!["exact_runner8geometry"])
    );
}
#[test]
#[ignore = "builds and measures optimized host binaries"]
fn core_links_ship_no_optional_capability_or_development_symbols_and_all_seed_is_refused() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut build = Command::new("cargo");
    build.current_dir(&root).args([
        "build",
        "-p",
        "exact-engine-interim",
        "--release",
        "--examples",
        "--config",
        "profile.release.lto=\"fat\"",
        "--config",
        "profile.release.opt-level=\"z\"",
        "--config",
        "profile.release.strip=false",
    ]);
    for p in ["exact-kernel", "exact-runner", "taffy"] {
        build.args([
            "--config",
            &format!("profile.release.package.{p}.opt-level=3"),
        ]);
    }
    let mut binaries = tools::artifacts(&mut build);
    let mut calls = Command::new("cargo");
    let args: Vec<_> = build
        .get_args()
        .map(|a| {
            a.to_str()
                .unwrap()
                .replace("exact-engine-interim", "exact-engine-calls")
        })
        .collect();
    binaries.extend(tools::artifacts(calls.current_dir(&root).args(args)));
    let app = root.join("apps/hello");
    let (plan, map) = contract::compile_path_mapped(&app.join("app.contract")).unwrap();
    let output = tempfile::tempdir().unwrap();
    let sites = output.path().join("hello.sites");
    std::fs::write(&sites, map.development_table(&plan.encode(), &app).unwrap()).unwrap();
    let delivered = output.path().join("hello.plan");
    std::fs::write(&delivered, plan.encode()).unwrap();
    let mut core = None;
    for name in ["core-host", "all-host", "calls-host"] {
        let binary = binaries.get(name).unwrap_or_else(|| panic!("tool {name} is missing; run cargo build --release -p exact-engine-interim --examples"));
        assert!(Command::new(binary)
            .arg(&delivered)
            .arg(&sites)
            .status()
            .unwrap()
            .success());
        let seen = symbols(binary);
        let bytes = std::fs::metadata(binary).unwrap().len();
        println!(
            "{name}: {bytes} unstripped bytes, symbols: {:?}",
            absent(&seen)
        );
        let stripped = output.path().join(format!("{name}-stripped"));
        std::fs::copy(binary, &stripped).unwrap();
        assert!(Command::new("xcrun")
            .arg("strip")
            .arg(&stripped)
            .status()
            .unwrap()
            .success());
        println!(
            "{name}: {} stripped bytes",
            std::fs::metadata(&stripped).unwrap().len()
        );
        if name == "calls-host" {
            assert!(
                seen.contains("exact_engine_calls"),
                "the calls seed links no calls"
            );
        } else if name == "core-host" {
            let reached: Vec<_> = AWAITED.iter().filter(|s| seen.contains(**s)).collect();
            assert_eq!(
                reached.len(),
                AWAITED.len(),
                "an awaited symbol is gone: move it to ABSENT"
            );
            core = Some(absent(&seen));
        } else {
            assert!(
                seen.contains("read_development_table"),
                "development seed lost its reader"
            );
            assert!(
                absent(&seen).is_err(),
                "ALL seed must fail the same absence check"
            );
        }
    }
    assert_eq!(core.unwrap(), Ok(()));
}
