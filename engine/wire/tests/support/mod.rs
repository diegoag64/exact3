#![allow(dead_code)]
#[allow(dead_code)]
pub mod fixtures;
use serde_json::Value;
use std::{
    io::Write,
    process::{Command, Stdio},
};
pub fn page(name: &str, rows: &[Value]) -> Vec<Value> {
    page_pair(
        name,
        rows,
        exact_engine_wire::DEVELOPMENT_PAGE_MODULE,
        exact_engine_wire::PAGE_MODULE,
    )
    .unwrap()
}
pub fn page_pair(
    name: &str,
    rows: &[Value],
    development: &str,
    production: &str,
) -> Result<Vec<Value>, String> {
    let dev = page_source(&format!("{name}-development"), rows, development);
    let prod = page_source(&format!("{name}-production"), rows, production);
    let behavioral = |row: &Value| {
        let mut row = row.clone();
        if let Some(object) = row.as_object_mut() {
            object.remove("counts");
            object.remove("elapsed_ms");
            if object.contains_key("bounded") {
                object.remove("burst");
                object.remove("retire");
            }
        }
        row
    };
    let mut errors = Vec::new();
    if dev.len() != rows.len() || prod.len() != rows.len() {
        errors.push(format!(
            "accepted rows: development {}, production {}, required {}",
            dev.len(),
            prod.len(),
            rows.len()
        ));
    }
    for (i, (a, b)) in dev.iter().zip(&prod).enumerate() {
        if behavioral(a) != behavioral(b) {
            errors.push(format!(
                "row {i}: development {} production {}",
                behavioral(a),
                behavioral(b)
            ));
        }
    }
    if errors.is_empty() {
        Ok(dev)
    } else {
        Err(errors.join("\n"))
    }
}
pub fn replace_once(source: &str, anchor: &str, replacement: &str) -> String {
    assert_eq!(
        source.matches(anchor).count(),
        1,
        "seed hook must match exactly once: {anchor}"
    );
    source.replace(anchor, replacement)
}
pub fn page_source(name: &str, rows: &[Value], source: &str) -> Vec<Value> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let directory = root.join(format!(
        "../../target/wire-tests/{name}-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&directory).unwrap();
    let module = directory.join("wire.mjs");
    std::fs::write(&module, source).unwrap();
    let mut child = Command::new("bun")
        .arg(root.join("tests/page.mjs"))
        .arg(&module)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("Bun runs page acceptance tests; generation itself requires only Rust");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(serde_json::to_string(rows).unwrap().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[allow(dead_code)]
pub fn rust_source(name: &str, source: &str, check: &str) -> bool {
    rust_mode(name, source, check, false)
}
pub fn rust_release_source(name: &str, source: &str, check: &str) -> bool {
    rust_mode(name, source, check, true)
}
fn rust_mode(name: &str, source: &str, check: &str, release: bool) -> bool {
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
        "../../target/wire-tests/{name}-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&directory).unwrap();
    let file = directory.join("seed.rs");
    std::fs::write(&file, format!("{source}\n{check}")).unwrap();
    let binary = directory.join("seed");
    let mut compiler = Command::new("rustc");
    compiler.args(["--edition=2021", "--test"]);
    if release {
        compiler.args(["-O", "-C", "debug-assertions=off"]);
    }
    let compiled = compiler.arg(&file).arg("-o").arg(&binary).output().unwrap();
    assert!(
        compiled.status.success(),
        "{}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    let output = Command::new(binary).arg("--nocapture").output().unwrap();
    eprintln!(
        "{name}: {}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output.status.success()
}
