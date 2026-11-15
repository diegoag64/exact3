use super::*;

#[test]
fn ownership_covers_every_file_in_the_declared_tree_and_nested_rows_win() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let owners = Owners::parse(&fs::read_to_string(root.join("owners.toml")).unwrap()).unwrap();
    assert_eq!(owners.row("host/web/src/lib.rs").unwrap().owner, "web");
    assert_eq!(owners.row("host/svg-file/src/lib.rs").unwrap().owner, "contract");
    let paths = git(root, &["ls-files", "-z"]).unwrap();
    let missing = owners.coverage(paths.split('\0').filter(|p| !p.is_empty()));
    assert!(missing.is_empty(), "{missing:?}");
    assert!(owners.row("unowned/path").is_err());
}
