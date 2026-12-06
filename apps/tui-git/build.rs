//! Precompile `terminal.contract` into `$OUT_DIR/terminal.plan` at build time so the
//! shipped binary decodes plan bytes directly without linking the Contract compiler (P9).

use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=terminal.contract");
    let plan = contract::compile_path_terminal(Path::new("terminal.contract"))
        .unwrap_or_else(|errs| panic!("compile terminal.contract failed: {errs:?}"));
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR")).join("terminal.plan");
    std::fs::write(&out, plan.encode()).expect("write precompiled terminal.plan");
}
