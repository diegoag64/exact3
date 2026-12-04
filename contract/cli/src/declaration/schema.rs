//! Compiler input exported from a first-party module schema.

use contract_syntax::{File, Span};
use serde_json::{json, Value};

pub(super) fn read(json: &Value, digest: &str, span: Span, file: &mut File) -> Result<(), String> {
    if json["schemaVersion"] != 1 {
        return Err("module-schema declaration must have `schemaVersion: 1`".into());
    }
    let package = json["name"].as_str().ok_or("declaration missing `name`")?;
    for op in json["operations"].as_array().into_iter().flatten() {
        let name = op["name"].as_str().ok_or("operation missing `name`")?;
        let slice = op["slice"].as_str().ok_or("operation missing `slice`")?;
        let options = &op["options"];
        let entry = json!({
            "send": name, "options": options, "answers": op["answers"],
            "substitute": { "schemaWire": options, "schemaShapes": json["shapes"] },
        });
        let mut module = super::module(&entry, package, json, span)?;
        module.request = format!("schema:{slice}:{digest}");
        file.modules.push(module);
    }
    Ok(())
}
