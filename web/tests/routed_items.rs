const _: &str = include_str!("../ratchets/navigation_container_boot.toml");
#[allow(dead_code)]
#[path = "support/records.rs"]
mod recorded;
use exact_static_web::{build, Build};
#[test]
#[ignore = "hourly: routed item resource fixture publishes"]
fn routed_item_resource_fixture_publishes() {
    let app =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/web-fixture/routed-items");
    for (development, output) in [
        (false, "EXACT_ROUTED_ITEMS_RELEASE_PAGE"),
        (true, "EXACT_ROUTED_ITEMS_PAGE"),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let result = build(&Build {
            app: app.clone(),
            out: temp.path().join("site"),
            development,
            fragment: None,
        });
        assert_eq!(result.exit_code, 0, "{:?}", result.findings);
        if let Some(path) = std::env::var_os(output) {
            std::fs::copy(temp.path().join("site/index.html"), path).unwrap();
        }
    }
}

#[test]
#[ignore = "hourly: navigation only shell fixture publishes"]
fn navigation_only_shell_fixture_publishes() {
    let app = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../apps/web-fixture/navigation-shell");
    let temp = tempfile::tempdir().unwrap();
    let result = build(&Build {
        app,
        out: temp.path().join("site"),
        development: true,
        fragment: None,
    });
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let html = std::fs::read_to_string(temp.path().join("site/index.html")).unwrap();
    let boot = "document.currentScript.remove();";
    assert_eq!(html.matches(boot).count(), 1);
    fn bytes(text: &str) -> (usize, usize) {
        let mut compressed = Vec::new();
        {
            let mut writer = brotli::CompressorWriter::new(&mut compressed, 4096, 11, 22);
            std::io::Write::write_all(&mut writer, text.as_bytes()).unwrap();
        }
        (text.len(), compressed.len())
    }
    let limits: toml::Value = recorded::ratchets();
    let accepts = |text: &str| {
        let (raw, br) = bytes(text);
        raw <= limits["navigation_container_boot"]["raw"]
            .as_integer()
            .unwrap() as usize
            && br
                <= limits["navigation_container_boot"]["brotli"]
                    .as_integer()
                    .unwrap() as usize
    };
    println!(
        "navigation container boot: raw={} Brotli={}",
        bytes(boot).0,
        bytes(boot).1
    );
    assert!(accepts(boot));
    assert!(!accepts(&format!("{boot} ")));
    if let Some(path) = std::env::var_os("EXACT_SHELL_PAGE") {
        std::fs::copy(temp.path().join("site/index.html"), path).unwrap();
    }
}

#[test]
#[ignore = "hourly: list default fixture publishes"]
fn list_default_fixture_publishes() {
    let app =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/web-fixture/list-default");
    let temp = tempfile::tempdir().unwrap();
    let result = build(&Build {
        app,
        out: temp.path().join("site"),
        development: true,
        fragment: None,
    });
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    if let Some(path) = std::env::var_os("EXACT_LIST_PAGE") {
        std::fs::copy(temp.path().join("site/index.html"), path).unwrap();
    }
}
