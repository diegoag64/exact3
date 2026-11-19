// Contributor-only records: publication code never links this module.
include!("record-index.rs");

pub fn json(name: &str) -> Value {
    let rows = read(&root().join("web/tests").join(name));
    if ["notes-bytes", "routes-bytes", "routes-awaited"].contains(&name) {
        Value::Array(rows.into_values().collect())
    } else {
        serde_json::to_value(rows).unwrap()
    }
}
pub fn write(name: &str, key: &str, value: &Value) {
    write_at(&root().join("web/tests").join(name), key, value);
}
pub fn write_at(directory: &Path, key: &str, value: &Value) {
    let path = directory.join(filename(key));
    let row = BTreeMap::from([(key, value)]);
    let bytes = serde_json::to_string_pretty(&row).unwrap() + "\n";
    if fs::read(&path).is_ok_and(|old| old == bytes.as_bytes()) {
        return;
    }
    fs::write(&path, bytes)
        .unwrap_or_else(|e| panic!("{}: cannot record {key}: {e}", path.display()));
}

pub fn byte_failures(files: &[Value], limits: &[Value]) -> Vec<String> {
    let mut failures = key_failures(
        files.iter().map(|r| r["file"].as_str().unwrap()),
        limits.iter().map(|r| r["file"].as_str().unwrap()),
    );
    failures.extend(
        files
            .iter()
            .flat_map(|f| {
                ["raw", "brotli"].into_iter().filter_map(|k| {
                    let limit = limits.iter().find(|l| l["file"] == f["file"]);
                    if limit.is_none_or(|l| f[k].as_u64().unwrap() > l[k].as_u64().unwrap()) {
                        Some(format!(
                            "{} {k}: {}; record what the growth buys beside its ceiling",
                            f["file"], f[k]
                        ))
                    } else {
                        None
                    }
                })
            })
            .collect::<Vec<_>>(),
    );
    failures
}
