use std::{fs, path::Path};

fn sources(directory: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, out);
        } else if path
            .extension()
            .is_some_and(|e| ["rs", "swift", "c", "h"].iter().any(|s| e == *s))
        {
            out.push(path);
        }
    }
}

#[test]
fn source_limits_and_session_ownership_hold() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut paths = Vec::new();
    sources(root, &mut paths);
    sources(&root.join("../scene"), &mut paths);
    for path in paths {
        let source = fs::read_to_string(&path).unwrap();
        assert!(
            source.lines().count() <= 1500,
            "{} exceeds 1500 lines",
            path.display()
        );
        for forbidden in [
            ["static", "mut"].join(" "),
            ["thread", "local!"].join("_"),
            ["lazy", "static!"].join("_"),
            ["Once", "Lock"].concat(),
            ["Lazy", "Lock"].concat(),
            ["static", "var"].join(" "),
        ] {
            assert!(
                !source.contains(&forbidden),
                "{} contains process state: {forbidden}",
                path.display()
            );
        }
    }
}

#[test]
fn applier_stays_below_five_hundred_lines() {
    let source = include_str!("../swift/Applier.swift");
    assert!(
        source.lines().count() < 500,
        "applier has {} lines",
        source.lines().count()
    );
}
