//! Compare the same paused operations and older images on different targets.
#[path = "../tests/support/checkpoint_fixtures.rs"]
mod checkpoint_fixtures;
#[path = "../tests/support/intl_targets.rs"]
mod intl_targets;
#[allow(dead_code)]
#[path = "../tests/sdk/runner.rs"]
mod runner;
#[path = "../tests/support/targets.rs"]
mod targets;

use exact_js_vm::Realm;
use exact_js_vm_api::JsRealm;
use std::fmt::Write;

fn lines(read_bundle: impl Fn(&str) -> String) -> String {
    runner::platform_cases::pinned_random_bytes();
    let mut lines = runner::replay(read_bundle);
    for (name, hex, expected) in checkpoint_fixtures::IMAGES {
        let image = checkpoint_fixtures::bytes(hex);
        let mut realm = checkpoint_fixtures::restore(&image).unwrap();
        let (answers, fuel) =
            checkpoint_fixtures::continue_from(&mut realm, name == "before-initializer");
        let turns: String = answers
            .iter()
            .zip(fuel)
            .map(|(answer, fuel)| format!("{answer}\t{fuel}\n"))
            .collect();
        assert_eq!(turns, expected, "snapshot fixture {name}");
        let checkpoint = Realm::encode_snapshot(&realm.snapshot().unwrap());
        let digest: String = checkpoint
            .digest
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        writeln!(
            lines,
            "snapshot/{name}\t{}\t{}\t{}\t{digest}",
            serde_json::to_string(&answers).unwrap(),
            realm.fuel_spent(),
            realm.charged_bytes()
        )
        .unwrap();
    }
    lines + &targets::lines() + &intl_targets::lines()
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    let bundles = std::path::PathBuf::from(
        std::env::var_os("S2_BUNDLES").expect("set S2_BUNDLES to the bundle output directory"),
    );
    let actual =
        lines(|name| std::fs::read_to_string(bundles.join(format!("{name}.mjs"))).unwrap());
    print!("{actual}");
    if std::env::args().nth(1).as_deref() != Some("--record") {
        runner::check(&actual, include_str!("sdk-replay.tsv")).unwrap();
    }
}

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(target_arch = "wasm32")]
fn bundle(name: &str) -> String {
    macro_rules! embedded {
        ($($bundle:literal),+) => {
            match name {
                $($bundle => include_str!(concat!(env!("S2_BUNDLES"), "/", $bundle, ".mjs"))),+,
                _ => panic!("missing embedded bundle {name}"),
            }
        };
    }
    embedded!(
        "zod4", "zod3", "effect", "rpc", "rest", "realtime", "convex", "graphql", "dates",
        "markdown", "count", "bell", "tide"
    )
    .into()
}

/// Exports one UTF-8 string to the example's JavaScript reader. The instance
/// is discarded after the reader copies the returned address and length.
#[cfg(target_arch = "wasm32")]
#[no_mangle]
pub extern "C" fn sdk_replay() -> u64 {
    let output = lines(bundle).leak();
    (u64::from(output.as_ptr() as u32) << 32) | u64::from(output.len() as u32)
}
