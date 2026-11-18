use super::*;

fn branches(file: &str, before: &str, first: &str, second: &str) -> (Repo, SubmitOptions) {
    let (repo, mut options, _) = setup();
    let owners = fs::read_to_string(repo.directory.path().join("owners.toml")).unwrap();
    repo.write("owners.toml", &format!("{owners}\n[[owner]]\npath='.gitattributes'\nowner='fixture'\n[[owner]]\npath='pieces.toml'\nowner='fixture'\n"));
    let attributes =
        fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../.gitattributes")).unwrap();
    repo.write(".gitattributes", &format!("{attributes}{file} merge=union\n"));
    repo.write(file, before);
    repo.commit();
    let base = git(repo.directory.path(), &["rev-parse", "HEAD"]).unwrap();
    repo.command(&["git", "update-ref", "refs/heads/main", &base]);
    repo.write(file, first);
    repo.write("leaf/first.txt", "first");
    repo.commit();
    let first = git(repo.directory.path(), &["rev-parse", "HEAD"]).unwrap();
    repo.command(&["git", "update-ref", "refs/heads/main", &first]);
    repo.command(&["git", "reset", "--hard", &base]);
    repo.write(file, second);
    repo.write("leaf/second.txt", "second");
    repo.commit();
    options.owner_override = Some("The fixture owns the ceiling table.".into());
    (repo, options)
}

fn piece(growths: &str) -> String {
    let grow = if growths.is_empty() { "[]".into() } else { format!("[\n{growths}]") };
    format!("[[piece]]\npath='leaf'\nceiling=10\ngrow={grow}\n")
}

#[test]
fn union_growths_land_through_the_queue() {
    for attributes in [None, Some("pieces.toml -merge\n")] {
        let (repo, options) = branches(
            "pieces.toml",
            &piece(""),
            &piece("[2, 'first'],\n"),
            &piece("[3, 'second'],\n"),
        );
        // The queue must read main's attributes even if the caller has removed its copy.
        match attributes {
            None => fs::remove_file(repo.directory.path().join(".gitattributes")).unwrap(),
            Some(text) => repo.write(".gitattributes", text),
        }
        let result = submit(&options);
        assert!(result.passed, "{result:?}");
        let merged = git(repo.directory.path(), &["show", "main:pieces.toml"]).unwrap();
        assert_eq!(crate::pieces::ceilings(&merged).unwrap()["leaf"], 15);
    }
}

#[test]
fn lane_merges_main_then_three_lanes_land_in_sequence() {
    let main = piece("[80, 'style observations'],\n");
    let lane = piece("[919, 'route state'],\n[54, 'history'],\n");
    let (repo, mut options) = branches("pieces.toml", &piece(""), &main, &lane);
    let base = git(repo.directory.path(), &["merge-base", "main", "HEAD"]).unwrap();
    repo.command(&["git", "branch", "lane/second", &base]);
    repo.command(&["git", "branch", "lane/third", &base]);
    repo.command(&["git", "-c", "commit.gpgsign=false", "merge", "--no-edit", "main"]);
    let output = fs::read_to_string(repo.directory.path().join("pieces.toml")).unwrap();
    assert_eq!(
        output,
        piece("[919, 'route state'],\n[54, 'history'],\n[80, 'style observations'],\n")
    );
    let result = submit(&options);
    assert!(result.passed, "{result:?}");
    crate::pieces::transition(&main, &output).unwrap();
    for (branch, amount, reason, expected) in
        [("lane/second", 2, "second lane", 1065), ("lane/third", 3, "third lane", 1068)]
    {
        repo.command(&["git", "checkout", "-q", branch]);
        assert_eq!(git(repo.directory.path(), &["rev-parse", "HEAD"]).unwrap(), base);
        repo.write("pieces.toml", &piece(&format!("[{amount}, '{reason}'],\n")));
        repo.commit();
        // A real queue-direction merge pins the union order before submission.
        let parent = git(repo.directory.path(), &["rev-parse", "HEAD"]).unwrap();
        repo.command(&["git", "checkout", "-qb", "queue-preview", "main"]);
        repo.command(&["git", "-c", "commit.gpgsign=false", "merge", "--no-edit", branch]);
        let preview = fs::read_to_string(repo.directory.path().join("pieces.toml")).unwrap();
        crate::pieces::transition(&output, &preview).unwrap();
        repo.command(&["git", "checkout", "-q", branch]);
        repo.command(&["git", "branch", "-D", "queue-preview"]);
        assert_eq!(git(repo.directory.path(), &["rev-parse", "HEAD"]).unwrap(), parent);
        options.branch = branch.into();
        let result = submit(&options);
        assert!(result.passed, "{result:?}");
        let landed = git(repo.directory.path(), &["show", "main:pieces.toml"]).unwrap();
        assert_eq!(landed, preview.trim_end());
        assert_eq!(crate::pieces::ceilings(&landed).unwrap()["leaf"], expected);
    }
}

#[test]
fn union_damaged_ceilings_are_refused_by_row_before_the_gate() {
    let base = piece("[2, 'retained'],\n");
    for (a, b, expected) in [
        (
            base.replace("ceiling=10", "ceiling=12"),
            base.replace("ceiling=10", "ceiling=13"),
            "retain existing growths",
        ),
        (
            piece("").replace("ceiling=10", "ceiling=12"),
            piece("[2, 'retained'],\n[3, 'other'],\n"),
            "concurrent base change",
        ),
        (piece("[2, 'retained'],\n[3, 'other'],\n"), piece(""), "retain existing growths"),
        (
            piece("[2, 'retained'],\n[3, 'same'],\n"),
            piece("[2, 'retained'],\n[3, 'same'],\n"),
            "share an entry",
        ),
    ] {
        let (repo, options) = branches("pieces.toml", &base, &a, &b);
        let before = git(repo.directory.path(), &["rev-parse", "main"]).unwrap();
        let result = submit_with(&options, |_, _| panic!("damaged merge reached the gate"));
        assert!(!result.passed, "{result:?}");
        assert!(
            result.failures[0].reason.contains("piece[leaf]")
                && result.failures[0].reason.contains(expected),
            "{result:?}"
        );
        assert_eq!(git(repo.directory.path(), &["rev-parse", "main"]).unwrap(), before);
    }
}

#[test]
fn seeded_old_growth_damage_is_refused_before_the_queue_gate() {
    let base = piece("[2, 'first'],\n[3, 'second'],\n");
    let valid = piece("[4, 'inserted'],\n[2, 'first'],\n[3, 'second'],\n");
    for seed in [
        base.replace("2, 'first'", "4, 'first'"),
        base.replace("'first'", "'edited'"),
        piece("[3, 'second'],\n"),
        piece("[3, 'second'],\n[2, 'first'],\n"),
        piece("[2, 'first'],\n[2, 'first'],\n[3, 'second'],\n"),
    ] {
        let (repo, options) = branches("pieces.toml", &base, &valid, &seed);
        let before = git(repo.directory.path(), &["rev-parse", "main"]).unwrap();
        let result = submit_with(&options, |_, _| panic!("damaged growth reached the gate"));
        assert!(!result.passed, "{result:?}");
        assert!(result.failures[0].reason.contains("piece[leaf]"), "{result:?}");
        assert_eq!(git(repo.directory.path(), &["rev-parse", "main"]).unwrap(), before);
    }
}

#[test]
fn union_scalar_format_seed_is_invalid_toml() {
    let before = "[[piece]]\npath='leaf'\nceiling=10\n";
    let (repo, _) =
        branches("pieces.toml", before, &before.replace("10", "12"), &before.replace("10", "13"));
    let tree = git(repo.directory.path(), &["merge-tree", "--write-tree", "main", "HEAD"]).unwrap();
    let text = git(repo.directory.path(), &["show", &format!("{tree}:pieces.toml")]).unwrap();
    let error = crate::pieces::validate(&text).unwrap_err();
    assert!(error.contains("piece[leaf]") && error.contains("duplicate key"), "{error}");
}

#[test]
fn union_units_collapse_headers_and_can_accept_hybrids() {
    let a = "[[unit]]\ncheck='true'\ngate=true\npaths=['leaf']\nbudget_ms=100\nmeasured_ms=50\n";
    let b = "[[unit]]\ncheck='false'\ngate=false\npaths=['spare']\n";
    let (repo, _) = branches("loop/tables/units.toml", "", a, b);
    let tree = git(repo.directory.path(), &["merge-tree", "--write-tree", "main", "HEAD"]).unwrap();
    let text =
        git(repo.directory.path(), &["show", &format!("{tree}:loop/tables/units.toml")]).unwrap();
    repo.write("loop/tables/units.toml", &text);
    let error = crate::units::Units::load(repo.directory.path(), None).err().unwrap();
    assert!(error.contains("duplicate key"), "{error}");
    // Interleaved duplicate fields refuse, but a valid hybrid silently changes a command's inputs.
    repo.write("loop/tables/units.toml", &format!("{a}check='false'\n{b}"));
    assert!(crate::units::Units::load(repo.directory.path(), None).is_err());
    repo.write("loop/tables/units.toml", &a.replace("['leaf']", "['spare']"));
    assert!(crate::units::Units::load(repo.directory.path(), None).is_ok());
}

#[test]
fn union_apple_scalar_edits_duplicate_keys() {
    let before = "applier_lines=10\nswift_lines=20\n";
    let (repo, _) = branches(
        "apple/ratchets.toml",
        before,
        &before.replace("=10", "=12"),
        &before.replace("=10", "=13"),
    );
    let tree = git(repo.directory.path(), &["merge-tree", "--write-tree", "main", "HEAD"]).unwrap();
    let text =
        git(repo.directory.path(), &["show", &format!("{tree}:apple/ratchets.toml")]).unwrap();
    assert!(toml::from_str::<toml::Value>(&text)
        .unwrap_err()
        .to_string()
        .contains("duplicate key"));
}

#[test]
fn a_fold_alone_lands_through_the_queue() {
    let base = piece("[2, 'retained'],\n");
    let folded = piece("").replace("ceiling=10", "ceiling=12");
    let (repo, options) = branches("pieces.toml", &base, &base, &folded);
    let result = submit(&options);
    assert!(result.passed, "{result:?}");
    let merged = git(repo.directory.path(), &["show", "main:pieces.toml"]).unwrap();
    assert_eq!(crate::pieces::ceilings(&merged).unwrap()["leaf"], 12);
}
