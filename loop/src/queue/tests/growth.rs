use super::*;

fn branches(file: &str, before: &str, first: &str, second: &str) -> (Repo, SubmitOptions) {
    let (repo, mut options, _) = setup();
    let owners = fs::read_to_string(repo.directory.path().join("owners.toml")).unwrap();
    repo.write("owners.toml", &format!("{owners}\n[[owner]]\npath='.gitattributes'\nowner='fixture'\n[[owner]]\npath='pieces.toml'\nowner='fixture'\n"));
    if file != crate::units::SETTINGS && crate::units::file_unit(file).is_none() {
        repo.write(".gitattributes", &format!("{file} merge=union\n"));
    }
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
    format!("[[piece]]\npath='leaf'\nceiling=10\ngrow=[\n{growths}]\n")
}

#[test]
fn union_growths_land_through_the_queue() {
    let first = piece("[2, 'first'],\n");
    let second = piece("[3, 'second'],\n");
    for (left, right, attributes) in
        [(&first, &second, None), (&second, &first, Some("pieces.toml -merge\n"))]
    {
        let (repo, options) = branches("pieces.toml", &piece(""), left, right);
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
fn shared_append_is_refused_before_the_queue_gate() {
    let base = piece("[2, 'retained'],\n");
    let both = piece("[2, 'retained'],\n[3, 'same'],\n");
    let (_repo, options) = branches("pieces.toml", &base, &both, &both);
    let result = submit_with(&options, |_, _| panic!("coalesced append reached the gate"));
    assert!(result.failures[0].reason.contains("changes line counts"), "{result:?}");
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
    ] {
        let (repo, options) = branches("pieces.toml", &base, &valid, &seed);
        let before = git(repo.directory.path(), &["rev-parse", "main"]).unwrap();
        let result = submit_with(&options, |_, _| panic!("damaged growth reached the gate"));
        assert!(!result.passed, "{result:?}");
        assert!(result.failures[0].reason.contains("pieces.toml"), "{result:?}");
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
    let folded = piece("").replace("ceiling=10", "ceiling=12").replace("[\n]", "[]");
    let (repo, options) = branches("pieces.toml", &base, &base, &folded);
    let result = submit(&options);
    assert!(result.passed, "{result:?}");
    let merged = git(repo.directory.path(), &["show", "main:pieces.toml"]).unwrap();
    assert_eq!(crate::pieces::ceilings(&merged).unwrap()["leaf"], 12);
}

#[test]
fn a_fold_and_an_append_refuse_in_both_parent_orders() {
    let base = piece("[2, 'retained'],\n");
    let fold = piece("").replace("ceiling=10", "ceiling=12").replace("[\n]", "[]");
    let append = piece("[2, 'retained'],\n[3, 'appended'],\n");
    for (left, right) in [(&fold, &append), (&append, &fold)] {
        let (_repo, options) = branches("pieces.toml", &base, left, right);
        let result = submit_with(&options, |_, _| panic!("concurrent fold reached the gate"));
        assert!(result.failures[0].reason.contains("changes base lines"), "{result:?}");
    }
}

#[test]
fn recorded_timings_refuse_two_remeasurements_of_one_command() {
    let file = crate::hourly::timings::FILE;
    let row = |seconds, builds| {
        format!("{{\"command\":\"fixture\",\"seconds\":{seconds},\"build_seconds\":{builds}}}\n")
    };
    for (left, right) in [(row(3, 1), row(1, 3)), (row(1, 3), row(3, 1))] {
        let (repo, options) = branches(file, "", &left, &right);
        let root = repo.directory.path();
        let before = git(root, &["rev-parse", "main"]).unwrap();
        let result = submit(&options);
        let gate = result.gate.as_ref().expect("checked the integrated candidate");
        assert!(!gate.verdict.passed);
        let reason = &gate.verdict.failures[0].reason;
        assert!(
            reason.contains("fixture")
                && reason.contains(&format!("{file}:1"))
                && reason.contains(&format!("{file}:2")),
            "{result:?}"
        );
        assert_eq!(git(root, &["rev-parse", "main"]).unwrap(), before);
    }
}

#[test]
fn union_deletion_cannot_return_when_a_neighbour_changes() {
    let timing = |name, seconds| {
        format!("{{\"command\":\"{name}\",\"seconds\":{seconds},\"build_seconds\":0}}")
    };
    for (path, deleted, old, new) in [
        (crate::hourly::timings::FILE, timing("deleted", 1), timing("kept", 1), timing("kept", 2)),
        (
            "loop/tables/units.toml",
            "selection_margin_ms = 29000".into(),
            "simulator_limit = 2".into(),
            "simulator_limit = 3".into(),
        ),
        (
            "loop/tables/loop-exception.toml",
            "name = 'old'".into(),
            "reason = 'old'".into(),
            "reason = 'new'".into(),
        ),
        (
            "loop/src/hourly/replay-ceilings.toml",
            "[measured_seconds]\nceiling = 10".into(),
            "[seconds]\nceiling = 10".into(),
            "[seconds]\nceiling = 12".into(),
        ),
    ] {
        let base = format!("{deleted}\n{old}\n");
        let removed = format!("{old}\n");
        let edited = format!("{deleted}\n{new}\n");
        for (left, right) in [(&removed, &edited), (&edited, &removed)] {
            let (repo, options) = branches(path, &base, left, right);
            let root = repo.directory.path();
            let before = git(root, &["rev-parse", "main"]).unwrap();
            let result = submit_with(&options, |_, _| panic!("{path}: deletion reached the gate"));
            assert!(result.failures[0].reason.contains(path), "{result:?}");
            assert_eq!(git(root, &["rev-parse", "main"]).unwrap(), before);
        }
    }
}

#[test]
fn removing_a_replay_bound_is_refused_even_in_a_sole_edit() {
    let file = crate::pieces::REPLAY;
    let base =
        "[seconds]\nceiling=10\n[shared_writers]\nceiling=2\n[measured_seconds]\nceiling=8\n";
    let removed = base.split("[measured_seconds]").next().unwrap();
    let (_repo, options) = branches(file, base, base, removed);
    let result = submit_with(&options, |_, _| panic!("missing replay bound reached the gate"));
    assert!(
        result.failures[0].reason.contains("replay-ceilings.toml#measured_seconds"),
        "{result:?}"
    );
}

#[test]
fn command_edits_cannot_pick_up_readings_made_for_the_old_command() {
    let file = "loop/tables/units/measured.toml";
    let base = "check = 'true # old'\nmeasured_ms = 5\nbudget_ms = 100\nreadings_ms = [1,2,3,4,5]\ngate = true\npaths = ['leaf']\n";
    let command = base.replace("# old", "# new");
    let measured = base.replace("[1,2,3,4,5]", "[2,3,4,5,5]");
    for (left, right) in [(&command, &measured), (&measured, &command)] {
        let (_repo, options) = branches(file, base, left, right);
        let result = submit_with(&options, |_, _| panic!("unmeasured command reached the gate"));
        assert!(result.failures[0].reason.contains("remeasure"), "{result:?}");
    }
}
