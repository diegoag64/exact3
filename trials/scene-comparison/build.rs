use serde_json::Value;
use std::{env, fs, path::PathBuf};
fn main() {
    println!("cargo:rerun-if-changed=tables/records.json");
    let table: Value =
        serde_json::from_str(&fs::read_to_string("tables/records.json").unwrap()).unwrap();
    let mut rust = String::new();
    let mut header = String::from("#include <stdint.h>\n#include <stddef.h>\n");
    let mut swift = String::from("// Generated from tables/records.json.\nimport Foundation\n");
    for record in ["Node", "State"] {
        rust.push_str(&format!(
            "#[derive(Clone, Debug, Default, PartialEq)]\n#[repr(C)]\npub struct {record} {{\n"
        ));
        swift.push_str(&format!("struct {record}Value {{\n"));
        for f in table[record].as_array().unwrap() {
            let (name, ty) = (f[0].as_str().unwrap(), f[1].as_str().unwrap());
            let (rt, ct, st) = match ty {
                "u32" => ("u32", "uint32_t", "UInt32"),
                "u64" => ("u64", "uint64_t", "UInt64"),
                "f32" => ("f32", "float", "Float"),
                "string" => ("String", "const char *", "String"),
                _ => panic!("unknown field type"),
            };
            rust.push_str(&format!("pub {name}: {rt},\n"));
            swift.push_str(&format!("let {name}: {st}\n"));
            let low = record.to_lowercase();
            let args = if record == "Node" {
                "p: *const Publication, i: usize"
            } else {
                "p: *const Publication"
            };
            let cargs = if record == "Node" {
                "const void *p, size_t i"
            } else {
                "const void *p"
            };
            header.push_str(&format!("{ct} sc_{low}_{name}({cargs});\n"));
            let read = if record == "Node" {
                format!("p.nodes[i].{name}")
            } else {
                format!("p.state.{name}")
            };
            let (ret, expr) = if ty == "string" {
                ("*const std::ffi::c_char", format!("{read}.as_ptr().cast()"))
            } else {
                (rt, read)
            };
            // Strings include a final NUL in publications; readers do not retain their pointer.
            // Accessors follow the record declarations below.
            let key = format!("{low}_{name}");
            let access = format!(
                "#[no_mangle]\npub unsafe extern \"C\" fn sc_{key}({args}) -> {ret} {{ let p = &*p; {expr} }}\n"
            );
            fs::write(
                PathBuf::from(env::var("OUT_DIR").unwrap()).join(format!("{key}.rs")),
                access,
            )
            .unwrap();
        }
        rust.push_str("}\n");
        swift.push_str("}\n");
        swift.push_str(&format!(
            "func read{record}(_ p: UnsafeRawPointer{} ) -> {record}Value {{\n{record}Value(\n",
            if record == "Node" { ", _ i: Int" } else { "" }
        ));
        let fields = table[record].as_array().unwrap();
        for (i, f) in fields.iter().enumerate() {
            let name = f[0].as_str().unwrap();
            let call = format!(
                "sc_{}_{}(p{})",
                record.to_lowercase(),
                name,
                if record == "Node" { ", i" } else { "" }
            );
            let value = if f[1] == "string" {
                format!("String(cString: {call}!)")
            } else {
                call
            };
            swift.push_str(&format!(
                "{name}: {value}{}\n",
                if i + 1 == fields.len() { "" } else { "," }
            ));
        }
        swift.push_str(")\n}\n");
    }
    for category in ["kinds", "roles", "events"] {
        for (key, value) in table[category].as_object().unwrap() {
            let name = format!("{}_{}", category, key).to_uppercase();
            rust.push_str(&format!("pub const {name}: u32 = {value};\n"));
            swift.push_str(&format!("let {name}: UInt32 = {value}\n"));
        }
    }
    for record in ["Node", "State"] {
        for f in table[record].as_array().unwrap() {
            let file = format!("{}_{}.rs", record.to_lowercase(), f[0].as_str().unwrap());
            rust.push_str(
                &fs::read_to_string(PathBuf::from(env::var("OUT_DIR").unwrap()).join(file))
                    .unwrap(),
            );
        }
    }
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    fs::write(out.join("records.rs"), rust).unwrap();
    fs::write(out.join("Records.h"), header).unwrap();
    fs::write(out.join("Records.swift"), swift).unwrap();
}
