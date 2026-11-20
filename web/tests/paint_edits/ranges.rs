use serde_json::Value;

/// Rebuild the whole table for the differential, including ranges from imported files.
pub fn sites_after(before: &Value, edit: &Value) -> Value {
    if edit.is_array() {
        return edit.clone();
    }
    let file = edit["file"]
        .as_str()
        .expect("compact edit names the shifted file");
    let end = edit["end"].as_i64().unwrap();
    let delta = edit["delta"].as_i64().unwrap();
    let line = edit["line"].as_i64().unwrap();
    let column = edit["column"].as_i64().unwrap();
    let advance = |offset: &mut Value, threshold| {
        let at = offset.as_i64().unwrap();
        if at >= threshold {
            *offset = (at + delta).into();
        }
    };
    fn ranges(value: &mut Value, file: &str, f: &impl Fn(&mut Value)) {
        match value {
            Value::Array(values) => {
                for value in values {
                    ranges(value, file, f);
                }
            }
            Value::Object(values) => {
                if values.get("file").and_then(Value::as_str) == Some(file)
                    && values.contains_key("start")
                    && values.contains_key("end")
                {
                    f(value);
                } else {
                    for value in values.values_mut() {
                        ranges(value, file, f);
                    }
                }
            }
            _ => {}
        }
    }
    let mut result = before.clone();
    for site in result.as_array_mut().unwrap() {
        if site["file"] == file {
            advance(&mut site["site"]["source"]["start"], end);
            advance(&mut site["site"]["source"]["end"], end);
            for (line_index, column_index) in [(0, 1), (2, 3)] {
                if site["position"][line_index] == line {
                    advance(&mut site["position"][column_index], column);
                }
            }
        }
        for member in ["origins", "selections", "modes"] {
            if let Some(value) = site.get_mut(member) {
                ranges(value, file, &|range| {
                    advance(&mut range["start"], end);
                    advance(&mut range["end"], end);
                    for (line_field, column_field) in [("line", "col"), ("end_line", "end_col")] {
                        if range[line_field] == line {
                            advance(&mut range[column_field], column);
                        }
                    }
                });
            }
        }
    }
    result
}
