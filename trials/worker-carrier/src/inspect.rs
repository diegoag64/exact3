use serde_json::{Value, json};
use std::collections::BTreeMap;
use wasmparser::{Parser, Payload};

pub fn module(bytes: &[u8]) -> Value {
    let mut sections = BTreeMap::new();
    let mut imports = Vec::new();
    let mut exports = Vec::new();
    let mut memories = Vec::new();
    let mut mutable_globals = Vec::new();
    let mut start = None;
    for payload in Parser::new(0).parse_all(bytes) {
        let payload = payload.unwrap();
        if let Some((section, range)) = payload.as_section() {
            *sections.entry(section).or_insert(0) += range.len();
        }
        match payload {
            Payload::ImportSection(rows) => {
                for import in rows {
                    let import = import.unwrap();
                    imports.push(json!([
                        import.module,
                        import.name,
                        format!("{:?}", import.ty)
                    ]));
                }
            }
            Payload::ExportSection(rows) => {
                for export in rows {
                    let export = export.unwrap();
                    exports.push(json!([export.name, format!("{:?}", export.kind)]));
                }
            }
            Payload::MemorySection(rows) => {
                for memory in rows {
                    let memory = memory.unwrap();
                    memories.push(json!({
                        "initialPages": memory.initial, "maximumPages": memory.maximum,
                        "shared": memory.shared, "memory64": memory.memory64
                    }));
                }
            }
            Payload::GlobalSection(rows) => {
                for (index, global) in rows.into_iter().enumerate() {
                    let global = global.unwrap();
                    if global.ty.mutable {
                        mutable_globals.push(json!([index, global.ty.content_type.to_string()]));
                    }
                }
            }
            Payload::StartSection { func, .. } => start = Some(func),
            _ => {}
        }
    }
    json!({
        "imports": imports, "exports": exports, "memories": memories,
        "mutableGlobals": mutable_globals, "start": start, "sectionPayloadBytes": sections,
    })
}
