use super::*;
use serde_json::json;

#[test]
fn canvas_clock_follows_the_plan_without_adding_an_archive() {
    for (source, clock) in [
        (
            include_str!("../../tests/canvas/retired-wake.contract"),
            true,
        ),
        (
            include_str!("../../tests/canvas/resident/app.contract"),
            false,
        ),
    ] {
        let plan = contract::compile(source).unwrap();
        let selected = Configuration::for_plan(&plan);
        assert!(!selected.field_events);
        assert_eq!(selected.seek_clock, clock);
    }
    for simulator in [false, true] {
        assert_eq!(super::super::archive_recipes(simulator).len(), 50);
    }
}

#[test]
fn canvas_input_only_registry_matches_the_product_capture_entries() {
    use super::super::captured_inputs::{emit_field_entries, FieldEntries};

    let plan = contract::compile(
        r#"component App
  state revealed = false
  state saved = ""
  action store(value: string)
    saved = value
  view
    column
      canvas surface=rectangle(2) width=12 height=12
      input type=(revealed ? "text" : "password") value=saved input=store aria-label="Editor"
"#,
    )
    .unwrap();
    assert!(crate::selection::native(&plan, "Canvas"));
    let selected = Configuration::for_plan(&plan);
    assert!(selected.secure_field && !selected.field_events);
    let (mut product_header, mut product_swift) = (String::new(), String::new());
    emit_field_entries(
        &mut Vec::new(),
        &mut product_header,
        &mut product_swift,
        FieldEntries {
            origin: false,
            canvas: true,
            selected: None,
            companion: false,
            submit: selected.field_submit,
            completion: true,
            image_queue_probe: false,
            secure: selected.secure_field,
            shown: selected.field_events,
        },
    );
    assert!(product_header.contains("exact_canvas_field_edit_queued"));
    assert!(!product_header.contains("field_completed"));
    assert!(!product_swift.contains("var capture = FieldCapture()"));
    let (registry_header, registry_swift) = crate::selection::swift(&plan.encode()).unwrap();
    for (output, registry, product) in [
        ("header", registry_header, product_header),
        ("Swift", registry_swift, product_swift),
    ] {
        assert!(!product.contains("text_with_capture"));
        assert_eq!(
            registry.contains("text_with_capture"),
            product.contains("text_with_capture"),
            "Canvas input-only registry {output} must agree with the product's capture entries"
        );
    }
}

#[test]
fn canvas_archive_must_be_reported_by_the_selected_manifest() {
    let record = |manifest: &str, crate_type: &str, output: &str| {
        json!({
            "reason": "compiler-artifact",
            "manifest_path": manifest,
            "target": {"crate_types": [crate_type]},
            "filenames": [output]
        })
    };
    let manifest = Path::new("canvas-link/Cargo.toml");
    let path = "cargo-products/selected.a";
    let dependency = record(
        "dependency/Cargo.toml",
        "staticlib",
        "cargo-products/dependency.a",
    );
    let wrong_type = record(manifest.to_str().unwrap(), "rlib", path);
    let selected = record(manifest.to_str().unwrap(), "staticlib", path);
    let without_product = format!("{dependency}\n{wrong_type}");
    assert!(product_archive(&without_product, manifest)
        .unwrap_err()
        .to_string()
        .contains("did not report the Canvas product archive"));
    assert_eq!(
        product_archive(&format!("{without_product}\n{selected}"), manifest).unwrap(),
        Path::new(path)
    );
    assert!(
        product_archive(&format!("{selected}\n{selected}"), manifest)
            .unwrap_err()
            .to_string()
            .contains("more than one Canvas product archive")
    );
}

#[test]
fn canvas_resident_defines_follow_plan_status_and_inert() {
    let stub = contract::compile_path(&root().join("apple/development/app.contract")).unwrap();
    assert!(!crate::selection::status_announcements(&stub));
    assert!(!prebuilt::authored_inert(&stub));

    for (name, source, want_status, want_inert) in [
        (
            "plain",
            "component App\n  view\n    canvas surface=tile width=40 height=40\n",
            false,
            false,
        ),
        (
            "status",
            "component App\n  view\n    column\n      canvas surface=tile width=40 height=40\n      text \"Ready\" role=\"status\"\n",
            true,
            false,
        ),
        (
            "inert",
            "component App\n  state held = false\n  view\n    column inert=held\n      canvas surface=tile width=40 height=40\n",
            false,
            true,
        ),
        (
            "both",
            "component App\n  state held = false\n  view\n    column inert=held\n      canvas surface=tile width=40 height=40\n      text \"Ready\" role=\"status\"\n",
            true,
            true,
        ),
    ] {
        let plan = contract::compile(source).unwrap();
        let config = Configuration::for_plan(&plan);
        assert_eq!(config.status_announcements, want_status, "{name}");
        assert_eq!(config.authored_inert, want_inert, "{name}");
        let product = CanvasProduct {
            archive: PathBuf::new(),
            rust_flags: String::new(),
            rust_features: String::new(),
            drawers: vec!["tile".into()],
            fixture: false,
            images: config.images,
            clock: config.seek_clock,
            field_events: config.field_events,
            secure_field: config.secure_field,
            field_change: config.field_change,
            field_submit: config.field_submit,
            field_keys: config.field_keys,
            hover: config.hover,
            accessibility_hidden: config.accessibility_hidden,
            status_announcements: config.status_announcements,
            authored_inert: config.authored_inert,
            prompt_fields: config.prompt_fields,
        };
        for (label, kind) in [
            ("canvas", ResidentKind::Canvas),
            ("canvas-calls", ResidentKind::CanvasCalls),
        ] {
            let defines = product.resident_swift_defines(kind);
            let has = |flag: &str| defines.windows(2).any(|pair| pair == ["-D", flag]);
            assert_eq!(has("STATUS_ANNOUNCEMENTS"), want_status, "{name} {label}");
            assert_eq!(has("AUTHORED_INERT"), want_inert, "{name} {label}");
        }
    }
}
