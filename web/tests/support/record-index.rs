include!("ratchets.rs");

use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

fn filename(key: &str) -> String {
    key.replace('%', "%25").replace('/', "%2F") + ".json"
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
