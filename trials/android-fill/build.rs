use std::{env, fs, path::PathBuf};

fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let source = manifest.join("../../apps/apple-list/app.contract");
    contract::rerun_if_changed(&source);
    let plan = contract::compile_path(&source).unwrap_or_else(|e| {
        panic!("failed to compile {}: {e}", source.display());
    });
    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR")).join("apple-list.plan");
    fs::write(&out, plan.encode()).unwrap_or_else(|e| {
        panic!("failed to write {}: {e}", out.display());
    });
}
