//! Produces the size probes' programs with the current bytecode encoder.
use exact_js_vm_api::{
    bytecode::{BytecodeArtifact, Function, Op},
    BuiltinUnit,
};
use std::{env, fs, path::PathBuf};

fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    for (name, typed) in [("number-core.bin", false), ("number-typed.bin", true)] {
        let mut entry = Function::new("main", if typed { 2 } else { 1 });
        entry.emit(Op::LoadInt, &[0, 42]);
        if typed {
            entry.emit(Op::NewArrayBuffer, &[1, 0]);
            entry.emit(Op::BufferByteLen, &[0, 1]);
        }
        entry.emit(Op::Return, &[0]);
        let mut artifact = BytecodeArtifact::new(vec![entry]);
        if typed {
            artifact.required_units |= BuiltinUnit::TypedArrays as u32;
        }
        fs::write(out.join(name), artifact.encode()).unwrap();
    }

    let optional = compile(
        r#"export function main() {
            const proxy = new Proxy({n: new ArrayBuffer(42).byteLength}, {});
            return /^\d+$/.test(String(proxy.n)) ? proxy.n : 0;
        }"#,
    );
    fs::write(out.join("number-optional.bin"), optional.encode()).unwrap();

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
        let artifact = compile(source);
        let mut bytes = artifact.required_units.to_le_bytes().to_vec();
        bytes.extend(artifact.encode());
        fs::write(out.join(name), bytes).unwrap();
    }
}

fn compile(source: &str) -> BytecodeArtifact {
    let module = exact_js_syntax::parse(
        source,
        exact_js_syntax::Mode::Module,
        &exact_js_syntax::Options::default(),
    )
    .expect("probe source");
    exact_js_compile::compile_artifact(&module).expect("probe bytecode")
}
