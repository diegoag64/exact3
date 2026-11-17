use super::*;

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
