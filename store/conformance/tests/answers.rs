use exact_store_conformance::named_answers;
use exact_store_memory::Directories;
use std::path::Path;

#[test]
fn reference_named_answers() {
    named_answers(&Directories::default(), Path::new("answers"));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn sqlite_named_answers() {
    let directory = tempfile::tempdir().unwrap();
    named_answers(&exact_store_sqlite::SqliteDirectory, directory.path());
}
