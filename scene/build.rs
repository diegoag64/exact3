use std::{env, fmt::Write, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=tables/scene.json");
    let table: serde_json::Value =
        serde_json::from_str(&fs::read_to_string("tables/scene.json").unwrap()).unwrap();
    let mut rust = format!("pub const SCHEMA: u32 = {};\n", table["version"]);
    let mut c = String::from("#pragma once\n#include <stdint.h>\n");
    let mut swift = String::from("// Generated from scene/tables/scene.json.\nimport Foundation\n");
    writeln!(swift, "let sceneSchema: UInt32 = {}", table["version"]).unwrap();
    for (name, values) in [
        ("Tier", table["tiers"].as_array().unwrap().clone()),
        (
            "Kind",
            table["kinds"]
                .as_array()
                .unwrap()
                .iter()
                .map(|k| k["name"].clone())
                .collect(),
        ),
    ] {
        writeln!(
            rust,
            "#[derive(Clone, Copy, Debug, PartialEq, Eq)]\n#[repr(u32)]\npub enum {name} {{"
        )
        .unwrap();
        writeln!(swift, "enum Scene{name}: UInt32 {{").unwrap();
        for (i, value) in values.iter().enumerate() {
            let value = value.as_str().unwrap();
            writeln!(rust, "{value} = {i},").unwrap();
            writeln!(swift, "case {} = {i}", value.to_lowercase()).unwrap();
        }
        rust.push_str("}\n");
        swift.push_str("}\n");
    }
    rust.push_str("impl Kind { pub fn tier(self) -> Tier { match self {\n");
    for kind in table["kinds"].as_array().unwrap() {
        writeln!(
            rust,
            "Self::{} => Tier::{},",
            kind["name"].as_str().unwrap(),
            kind["tier"].as_str().unwrap()
        )
        .unwrap();
    }
    rust.push_str("}}}\n");
    for record in table["records"].as_array().unwrap() {
        let name = record["name"].as_str().unwrap();
        writeln!(rust, "#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]\n#[repr(C)]\npub struct {name} {{").unwrap();
        writeln!(c, "typedef struct ExactScene{name} {{").unwrap();
        writeln!(
            swift,
            "struct Scene{name} {{\nlet raw: UnsafePointer<ExactScene{name}>"
        )
        .unwrap();
        for field in record["fields"].as_array().unwrap() {
            let field_name = field[0].as_str().unwrap();
            let ty = field[1].as_str().unwrap();
            let (ct, st) = match ty {
                "u32" => ("uint32_t", "UInt32"),
                "u64" => ("uint64_t", "UInt64"),
                "f32" => ("float", "Float"),
                _ => panic!("unknown schema type {ty}"),
            };
            writeln!(rust, "pub {field_name}: {ty},").unwrap();
            writeln!(c, "{ct} {field_name};").unwrap();
            writeln!(
                swift,
                "var {field_name}: {st} {{ raw.pointee.{field_name} }}"
            )
            .unwrap();
        }
        rust.push_str("}\n");
        writeln!(c, "}} ExactScene{name};").unwrap();
        swift.push_str("}\n");
    }
    swift.push_str(r#"
extension SceneNode {
    var sceneTier: SceneTier { SceneTier(rawValue: tier)! }
    var frame: CGRect { CGRect(x: Double(x), y: Double(y), width: Double(width), height: Double(height)) }
    func text(in arena: UnsafePointer<UInt8>) -> String {
        String(decoding: UnsafeBufferPointer(start: arena.advanced(by: Int(text_offset)), count: Int(text_count)), as: UTF8.self)
    }
}
"#);
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(out.join("scene.rs"), rust).unwrap();
    fs::write(out.join("Scene.h"), c).unwrap();
    fs::write(out.join("Scene.swift"), swift).unwrap();
}
