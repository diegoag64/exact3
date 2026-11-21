use sha2::{Digest, Sha256};
use std::{fs, path::Path};

#[test]
#[ignore = "Publishes the drawing fixture for the browser commit-window check"]
fn publish_commit_window_drawing() {
    let output = std::env::var_os("EXACT_COMMIT_WINDOWS_DRAWING")
        .expect("Set EXACT_COMMIT_WINDOWS_DRAWING to a fresh output directory");
    let output = Path::new(&output);
    let app = output.join("app");
    fs::create_dir_all(&app).unwrap();
    for (file, source) in [
        ("app.json", include_str!("commit-windows/drawing/app.json")),
        (
            "app.contract",
            include_str!("commit-windows/drawing/app.contract"),
        ),
    ] {
        fs::write(app.join(file), source).unwrap();
    }
    let signature = r#"{"version":3,"args":[{"Scalar":"Number"}]}"#;
    let mut hash = Sha256::new();
    hash.update(b"exact-rectangle-drawer\0");
    hash.update(signature);
    let id = u32::from_le_bytes(hash.finalize()[..4].try_into().unwrap());
    let signature = signature
        .bytes()
        .map(|byte| format!("\\{byte:02x}"))
        .collect::<String>();
    let wasm = wat::parse_str(format!(
        r#"(module
            (@custom "exact.drawer.layout" "{signature}")
            (memory (export "memory") 1 1)
            (global (export "__heap_base") i32 (i32.const 256))
            (func (export "draw_layout") (result i32) i32.const {id})
            (func (export "draw_run") (param i32 i32 i32) (result i32) i32.const 0))"#
    ))
    .unwrap();
    fs::write(app.join("paint.wasm"), wasm).unwrap();
    for (mode, development) in [("release", false), ("development", true)] {
        let result = exact_static_web::build(&exact_static_web::Build {
            app: app.clone(),
            out: output.join(mode),
            development,
            fragment: None,
        });
        assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    }
}
