//! Optional vector records and UIKit admission are declared beside the core table.
use serde_json::Value;
pub fn select(table: &Value, enabled: bool) -> Value {
    let mut out = table.clone();
    if enabled {
        for row in out["roles"].as_array_mut().unwrap() {
            if row["name"] == "image" {
                row["feature"] = Value::Null;
            }
        }
        for key in ["version", "core_version", "typography_version", "native_version"] {
            if !out[key].is_null() {
                out[key] = Value::from(
                    table["vector_version"].as_u64().unwrap()
                        + if std::env::var_os("CARGO_CFG_EXACT_NATIVE").is_some() {
                            2
                        } else if std::env::var_os("CARGO_CFG_EXACT_TYPOGRAPHY").is_some() {
                            1
                        } else {
                            0
                        },
                );
            }
        }
        for row in out["kinds"].as_array_mut().unwrap() {
            if let Some(replacement) =
                table["vector_kinds"].as_array().unwrap().iter().find(|r| r["name"] == row["name"])
            {
                *row = replacement.clone();
            }
        }
    } else {
        out["tables"].as_array_mut().unwrap().retain(|r| r["feature"] != "vectors");
    }
    out
}
pub fn headers(table: &Value, flavor: u64) -> Value {
    let mut out = select(table, true);
    for key in ["version", "core_version", "typography_version", "native_version"] {
        if !out[key].is_null() {
            out[key] = Value::from(table["vector_version"].as_u64().unwrap() + flavor);
        }
    }
    if flavor < 2 {
        for key in ["tables", "records"] {
            out[key].as_array_mut().unwrap().retain(|r| r["feature"] != "native");
        }
    }
    for row in out["tables"].as_array_mut().unwrap() {
        if flavor == 0 {
            continue;
        }
        if let Some(fields) = row["typography_fields"].as_array().cloned() {
            row["fields"].as_array_mut().unwrap().extend(fields);
        }
    }
    out
}
