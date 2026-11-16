mod export;
fn main() {
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    for name in ["snapshot", "revision", "observation"] {
        let source = format!("../src/{name}.rs");
        println!("cargo:rerun-if-changed={source}");
        let text = std::fs::read_to_string(source).unwrap();
        let generated = export::exports(&text).expect("native image export generation");
        std::fs::write(out.join(format!("{name}.rs")), generated).unwrap();
    }
}
