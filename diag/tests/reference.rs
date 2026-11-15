//! `diag/REFERENCE.md` is what the diagnostic table generates (P15).

#[test]
fn the_reference_page_is_current() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("REFERENCE.md");
    let page = exact_diag::catalog::reference();
    if std::env::var_os("EXACT_BLESS").is_some() {
        std::fs::write(&path, page).unwrap();
        return;
    }
    let committed = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        committed == page,
        "diag/REFERENCE.md is not what the table generates; regenerate it with \
         `EXACT_BLESS=1 cargo test -p exact-diag --test reference`"
    );
}
