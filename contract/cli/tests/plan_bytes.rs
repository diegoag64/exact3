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
        for development in [false, true] {
            let (publication, _) =
                contract::compile_path_mapped_with_omissions(&path, development).unwrap();
            assert_eq!(bytes, publication.encode(), "{}", path.display());
        }
        rows.push_str(&format!(
            "{} {} {}\n",
            path.file_name().unwrap().to_str().unwrap(),
            bytes.len(),
            contract::plan_digest(&bytes)
        ));
    }
    assert_eq!(rows, include_str!("fixtures/plan-bytes.txt"));
}

#[test]
fn publication_keeps_each_surface_call_signature_beside_the_plan() {
    use contract_lower::SurfaceType::*;
    let entry =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/surface-signature.contract");
    let row = Record(vec![
        ("label".into(), String),
        ("title".into(), String),
        ("count".into(), Number),
    ]);
    let plain = contract::compile_path(&entry).unwrap().encode();
    for development in [false, true] {
        let (plan, map) =
            contract::compile_path_mapped_with_omissions(&entry, development).unwrap();
        assert_eq!(plain, plan.encode());
        assert_eq!(plan.surfaces.len(), 2);
        assert_eq!(
            map.surface_signature(exact_plan::SurfacesId(0)).unwrap(),
            [List(Box::new(row.clone()), Some(8)), Bool, Number]
        );
        assert_eq!(
            map.surface_signature(exact_plan::SurfacesId(1)).unwrap(),
            [row.clone(), String]
        );
    }
}
