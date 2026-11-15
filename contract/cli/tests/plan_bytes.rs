//! Inspection sites leave every accepted corpus plan byte unchanged.
use std::path::Path;

#[test]
fn corpus_plan_bytes_and_digest_do_not_move() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../corpus");
    let mut files: Vec<_> = std::fs::read_dir(&corpus)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "contract"))
        .collect();
    files.sort();
    let mut rows = String::new();
    for path in files {
        let Ok(plan) = contract::compile_path(&path) else {
            continue;
        };
        let bytes = plan.encode();
        let (mapped, _) = contract::compile_path_mapped(&path).unwrap();
        assert_eq!(bytes, mapped.encode(), "{}", path.display());
        rows.push_str(&format!(
            "{} {} {}\n",
            path.file_name().unwrap().to_str().unwrap(),
            bytes.len(),
            contract::plan_digest(&bytes)
        ));
    }
    assert_eq!(rows, include_str!("fixtures/plan-bytes.txt"));
}
