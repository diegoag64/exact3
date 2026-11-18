const _: &str = include_str!("../ratchets/activation_initializers.toml");
#[allow(dead_code)]
#[path = "support/records.rs"]
mod recorded;
use exact_static_web::{build, Build};
#[test]
#[ignore = "hourly: activation initializers publish in runner order"]
fn activation_initializers_publish_in_runner_order() {
    let app =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/web-fixture/state-inputs");
    let temp = tempfile::tempdir().unwrap();
    let result = build(&Build {
        app,
        out: temp.path().join("site"),
        development: false,
        fragment: None,
    });
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let html = std::fs::read_to_string(temp.path().join("site/index.html")).unwrap();
    if let Some(path) = std::env::var_os("EXACT_INITIALIZERS_PAGE") {
        std::fs::write(path, html).unwrap();
    }
}

#[test]
fn initializer_helper_bytes_are_selected_only_with_activation_inputs() {
    let app =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/web-fixture/state-inputs");
    let temp = tempfile::tempdir().unwrap();
    let result = build(&Build {
        app,
        out: temp.path().join("site"),
        development: false,
        fragment: None,
    });
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let html = std::fs::read_to_string(temp.path().join("site/index.html")).unwrap();
    let helper = html
        .split_once("let routeLocals=")
        .unwrap()
        .1
        .split_once("const view=()=>")
        .unwrap()
        .0;
    let actual = format!("let routeLocals={helper}");
    let old = include_str!("../src/route-instances.js");
    fn compressed(text: &str) -> usize {
        let mut output = Vec::new();
        {
            let mut writer = brotli::CompressorWriter::new(&mut output, 4096, 11, 22);
            std::io::Write::write_all(&mut writer, text.as_bytes()).unwrap();
        }
        output.len()
    }
    println!(
        "initializer instance helper: raw={} Brotli={} (delta raw={} Brotli={})",
        actual.len(),
        compressed(&actual),
        actual.len() as isize - old.len() as isize,
        compressed(&actual) as isize - compressed(old) as isize
    );
    let limits: toml::Value = recorded::ratchets();
    let accepts = |text: &str| {
        text.len()
            <= limits["activation_initializers"]["raw"]
                .as_integer()
                .unwrap() as usize
            && compressed(text)
                <= limits["activation_initializers"]["brotli"]
                    .as_integer()
                    .unwrap() as usize
    };
    assert!(accepts(&actual));
    let root = html
        .split_once("let initialized=false;")
        .unwrap()
        .1
        .split_once("initialized=true;}}")
        .unwrap()
        .0;
    let root = format!("let initialized=false;{root}initialized=true;}}}}");
    println!(
        "late-root initializer helper: raw={} Brotli={}",
        root.len(),
        compressed(&root)
    );
    assert!(
        root.len()
            <= limits["activation_initializers"]["root_raw"]
                .as_integer()
                .unwrap() as usize
            && compressed(&root)
                <= limits["activation_initializers"]["root_brotli"]
                    .as_integer()
                    .unwrap() as usize
    );

    let seeded = format!(
        "{actual}{}",
        "x".repeat(
            limits["activation_initializers"]["raw"]
                .as_integer()
                .unwrap() as usize
                + 1
                - actual.len()
        )
    );
    assert!(
        !accepts(&seeded),
        "a helper byte past the ceiling must fail"
    );
}
