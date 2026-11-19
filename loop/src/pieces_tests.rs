use super::*;

fn concurrent(base: &str, main: &str, branch: &str) -> Result<(), String> {
    super::concurrent(&rows(base)?, &rows(main)?, &rows(branch)?)
}

fn merged(base: &str, main: &str, branch: &str, output: &str) -> Result<(), String> {
    super::merged(&rows(base)?, &rows(main)?, &rows(branch)?, &rows(output)?)
}

use crate::tests::Repo;

fn piece(growths: &str) -> String {
    format!("[[piece]]\npath='leaf'\nceiling=10\ngrow=[\n{growths}]\n")
}

#[test]
fn real_union_merges_keep_growths_in_both_directions() {
    for lane_merges_main in [true, false] {
        let repo = Repo::new();
        let attributes =
            std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../.gitattributes"))
                .unwrap();
        repo.write(".gitattributes", &attributes);
        let base = piece("");
        let main = piece("[80, 'style observations'],\n");
        let lane = piece("[919, 'route state'],\n[54, 'history'],\n");
        repo.write("pieces.toml", &base);
        repo.commit();
        repo.command(&["git", "branch", "lane"]);
        repo.write("pieces.toml", &main);
        repo.commit();
        repo.command(&["git", "checkout", "-q", "lane"]);
        repo.write("pieces.toml", &lane);
        repo.commit();
        if !lane_merges_main {
            repo.command(&["git", "checkout", "-q", "main"]);
        }
        repo.command(&[
            "git",
            "-c",
            "commit.gpgsign=false",
            "merge",
            "--no-edit",
            if lane_merges_main { "main" } else { "lane" },
        ]);
        let output = std::fs::read_to_string(repo.directory.path().join("pieces.toml")).unwrap();
        let expected = if lane_merges_main {
            piece("[919, 'route state'],\n[54, 'history'],\n[80, 'style observations'],\n")
        } else {
            piece("[80, 'style observations'],\n[919, 'route state'],\n[54, 'history'],\n")
        };
        assert_eq!(output, expected);
        concurrent(&base, &main, &lane).unwrap();
        for parent in [&main, &lane] {
            transition(parent, &output).unwrap();
        }
        merged(&base, &main, &lane, &output).unwrap();
    }
}

#[test]
fn insertions_preserve_old_order_and_refuse_each_seed() {
    let before = piece("[2, 'first'],\n[3, 'second'],\n");
    let inserted =
        piece("[4, 'before'],\n[2, 'first'],\n[5, 'between'],\n[3, 'second'],\n[6, 'after'],\n");
    let other = piece("[2, 'first'],\n[7, 'other'],\n[3, 'second'],\n");
    transition(&before, &inserted).unwrap();
    concurrent(&before, &inserted, &other).unwrap();
    concurrent(&before, &other, &inserted).unwrap();
    let output = inserted.replace("[3, 'second']", "[7, 'other'],\n[3, 'second']");
    merged(&before, &inserted, &other, &output).unwrap();
    let shared = other.replace("7, 'other'", "5, 'between'");
    assert!(concurrent(&before, &inserted, &shared).unwrap_err().contains("share an entry"));
    for seed in [
        before.replace("2, 'first'", "4, 'first'"),
        before.replace("'first'", "'edited'"),
        piece("[3, 'second'],\n"),
        piece("[3, 'second'],\n[2, 'first'],\n"),
        piece("[2, 'first'],\n[2, 'first'],\n[3, 'second'],\n"),
        before.replace("ceiling=10", "ceiling=11"),
    ] {
        assert!(transition(&before, &seed).unwrap_err().contains("piece[leaf]"));
        assert!(concurrent(&before, &seed, &other).unwrap_err().contains("piece[leaf]"));
        assert!(concurrent(&before, &other, &seed).unwrap_err().contains("piece[leaf]"));
        assert!(merged(&before, &before, &before, &seed).unwrap_err().contains("piece[leaf]"));
    }
    // Equal sums must not hide extra entries once insertions are admitted.
    let seed = output.replace("[7, 'other']", "[7, 'other'],\n[8, 'extra'],\n[-8, 'offset']");
    assert!(merged(&before, &inserted, &other, &seed).unwrap_err().contains("growth entries"));
}

#[test]
fn seeded_growth_shapes_and_sums_are_refused_by_row() {
    for seed in [
        "grow=''",
        "grow=[1]",
        "grow=[[1]]",
        "grow=[[1,'',3]]",
        "grow=[[1,' ']]",
        "grow=[['1','reason']]",
        "grow=[[1,'reason'],[1,'reason']]",
        "grow=[[-11,'too low']]",
        "grow=[[9223372036854775807,'overflow'],[9223372036854775807,'overflow again']]",
        "ceiling=12",
    ] {
        let error = validate(&format!("[[piece]]\npath='leaf'\nceiling=10\n{seed}\n")).unwrap_err();
        assert!(error.contains("piece[leaf]"), "{seed}: {error}");
    }
    let error = validate("[[piece]]\nceiling=10\nceiling=12\npath='leaf'\n").unwrap_err();
    assert!(error.contains("piece[leaf]"), "{error}");
    let text = "[[piece]]\npath='leaf'\nceiling=10\ngrow=[[3,'extension'],[-2,'deletion']]\n";
    assert_eq!(ceilings(text).unwrap()["leaf"], 11);
}

#[test]
fn fold_is_exact_isolated_and_can_only_land_alone() {
    let before = "[[piece]]\npath='leaf'\nceiling=10\ngrow=[[2,'extension']]\n";
    let folded = "[[piece]]\npath='leaf'\nceiling=12\ngrow=[]\n";
    transition(before, folded).unwrap();
    for seed in [
        folded.replace("12", "13"),
        format!("{folded}check='changed'\n"),
        before.replace("extension", "rewritten"),
    ] {
        assert!(transition(before, &seed).unwrap_err().contains("piece[leaf]"));
    }
    let appended = before.replace("grow=[[2,'extension']]", "grow=[[2,'extension'],[3,'next']]");
    for (a, b) in [(folded, appended.as_str()), (appended.as_str(), folded)] {
        assert!(concurrent(before, a, b).unwrap_err().contains("piece[leaf]"));
    }
}

#[test]
fn seeded_lost_or_duplicated_merged_growth_is_refused() {
    let base = "[[piece]]\npath='leaf'\nceiling=10\ngrow=[]\n";
    let main = base.replace("[]", "[[2,'first']]");
    let branch = base.replace("[]", "[[3,'second']]");
    let output = base.replace("[]", "[[2,'first'],[3,'second']]");
    merged(base, &main, &branch, &output).unwrap();
    for seed in [
        &main,
        &branch,
        &output.replace("3,'second'", "4,'second'"),
        &output.replace("3,'second'", "3,'wrong row'"),
        &output.replace("[3,'second']]", "[3,'second'],[4,'extra'],[-4,'offset']]"),
    ] {
        assert!(merged(base, &main, &branch, seed).unwrap_err().contains("piece[leaf]"));
    }
}

#[test]
fn zero_sum_fold_still_refuses_a_concurrent_append() {
    let base = "[[piece]]\npath='leaf'\nceiling=10\ngrow=[[2,'extension'],[-2,'deletion']]\n";
    let folded = "[[piece]]\npath='leaf'\nceiling=10\ngrow=[]\n";
    let branch = base.replace("[-2,'deletion']]", "[-2,'deletion'],[1,'new']]");
    transition(base, folded).unwrap();
    merged(base, base, folded, folded).unwrap();
    assert!(concurrent(base, folded, &branch)
        .unwrap_err()
        .contains("concurrent base change or fold"));
    assert!(concurrent(base, &branch, folded)
        .unwrap_err()
        .contains("concurrent base change or fold"));
}
