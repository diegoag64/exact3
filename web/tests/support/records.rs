// Contributor-only records: publication code never links this module.
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};
pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find(|p| p.join("web/Cargo.toml").is_file())
        .expect("repository root")
        .to_path_buf()
}
fn filename(key: &str) -> String {
    key.replace('%', "%25").replace('/', "%2F") + ".json"
}
pub fn read(directory: &Path) -> BTreeMap<String, Value> {
    read_counted(directory).0
}
pub fn read_counted(directory: &Path) -> (BTreeMap<String, Value>, usize) {
    let mut reads = 0;
    let mut rows = BTreeMap::new();
    for entry in fs::read_dir(directory)
        .unwrap_or_else(|e| panic!("{}: restore the record directory: {e}", directory.display()))
    {
        let path = entry.unwrap().path();
        reads += 1;
        let row: BTreeMap<String, Value> = serde_json::from_slice(&fs::read(&path).unwrap())
            .unwrap_or_else(|e| panic!("{}: invalid record: {e}", path.display()));
        assert_eq!(
            row.len(),
            1,
            "{}: record must contain one key",
            path.display()
        );
        let (key, value) = row.into_iter().next().unwrap();
        assert_eq!(
            path.file_name().unwrap().to_str().unwrap(),
            filename(&key),
            "{}: unknown record filename for {key}",
            path.display()
        );
        assert!(
            rows.insert(key.clone(), value).is_none(),
            "duplicate record {key}"
        );
    }
    (rows, reads)
}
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
pub fn key_failures<'a>(
    expected: impl IntoIterator<Item = &'a str>,
    actual: impl IntoIterator<Item = &'a str>,
) -> Vec<String> {
    let expected: BTreeSet<_> = expected.into_iter().collect();
    let actual: BTreeSet<_> = actual.into_iter().collect();
    expected
        .difference(&actual)
        .map(|k| format!("missing record for known key {k}; run its recorder"))
        .chain(
            actual
                .difference(&expected)
                .map(|k| format!("record for unknown key {k}; remove it")),
        )
        .collect()
}
pub fn ratchets() -> toml::Value {
    let directory = root().join("web/ratchets");
    let mut rows = toml::Table::new();
    for entry in fs::read_dir(&directory).expect("restore web/ratchets") {
        let path = entry.unwrap().path();
        let row: toml::Table = toml::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(row.len(), 1, "{}: one ratchet key per file", path.display());
        for (key, value) in row {
            assert_eq!(
                path.file_stem().unwrap().to_str().unwrap(),
                key,
                "{}: unknown ratchet filename",
                path.display()
            );
            assert!(
                rows.insert(key.clone(), value).is_none(),
                "duplicate ratchet {key}"
            );
        }
    }
    toml::Value::Table(rows)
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
