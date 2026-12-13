use exact_macos::{
    build::{emit_links, select_for_plan},
    MacosAppConfig,
};
use std::path::Path;

#[cfg(target_os = "macos")]
#[test]
fn appkit_navigation_scroll_keeps_native_range_and_indicator_clearance() {
    use std::{fs, process::Command};
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("main.swift");
    let (scroll, _) = include_str!("../swift/Scroll.swift")
        .split_once("struct MacScrollReport {")
        .unwrap();
    fs::write(
        &source,
        format!("{scroll}\n{}", include_str!("ScrollInsets.swift")),
    )
    .unwrap();
    let output = Command::new("xcrun")
        .arg("swift")
        .arg(source)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn navigation_scroll_insets_link_only_for_native_viewport_sessions() {
    let cfg = MacosAppConfig::defaults_for("apple-navigation");
    let source =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/apple-navigation/app.contract");
    let plan = contract::compile_path(&source).unwrap();
    let selected = select_for_plan(&plan, &cfg, true);
    let (_, swift) = emit_links(&selected);
    assert!(swift.contains("exact_session_scroll_clearance("));
    assert!(swift.contains("row.scroll != 0"));
    let mut origin = selected;
    origin.origin = true;
    assert!(!emit_links(&origin)
        .1
        .contains("exact_session_scroll_clearance("));
}

#[cfg(target_os = "macos")]
#[test]
fn image_extension_follows_the_local_title_bar_with_one_bitmap() {
    let cfg = MacosAppConfig::defaults_for("apple-images");
    for edges in ["", " -exact-safe-area-extend=\"top start\""] {
        let plan = contract::compile(&format!(
            "component App\n  view\n    image \"symbol:star\"{edges}\n"
        ))
        .unwrap();
        let selected = select_for_plan(&plan, &cfg, true);
        let (_, swift) = emit_links(&selected);
        assert_eq!(
            swift.contains("NSBackgroundExtensionView()"),
            !edges.is_empty()
        );
    }
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("main.swift");
    std::fs::write(
        &source,
        concat!(
            include_str!("../swift/Images.swift"),
            include_str!("../../../apple/image-pipeline/ImageEdges.swift"),
            include_str!("ImageEdges.swift"),
        ),
    )
    .unwrap();
    let output = std::process::Command::new("xcrun")
        .arg("swift")
        .arg(source)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
