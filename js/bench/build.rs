//! Compiles the internationalisation size probes' programs, so their unit selection is the
//! compiler's: the probe executables link no compiler.
use std::{env, fs, path::PathBuf};

fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    for (name, source) in [
        // Reaches the unit through the global, as an app does.
        (
            "intl-probe.bin",
            "export function main() { return typeof globalThis.Intl; }",
        ),
        // The same shape without the unit.
        (
            "core-probe.bin",
            "export function main() { return typeof globalThis.Int1; }",
        ),
    ] {
        let module = exact_js_syntax::parse(
            source,
            exact_js_syntax::Mode::Module,
            &exact_js_syntax::Options::default(),
        )
        .expect("probe source");
        let artifact = exact_js_compile::compile_artifact(&module).expect("probe bytecode");
        let mut bytes = artifact.required_units.to_le_bytes().to_vec();
        bytes.extend(artifact.encode());
        fs::write(out.join(name), bytes).unwrap();
    }
}
