use std::{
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

/// The executable closure of a document can include a recorder before its activation.
#[allow(dead_code)]
pub fn inline_scripts(html: &str) -> String {
    html.split("<script>")
        .skip(1)
        .map(|part| {
            part.split_once("</script>")
                .expect("closed inline script")
                .0
        })
        .collect()
}
