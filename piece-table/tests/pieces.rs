use exact_piece_table::{ceilings, transition, validate};

fn piece(growths: &str) -> String {
    format!("[[piece]]\npath='leaf'\nceiling=10\ngrow=[\n{growths}]\n")
}

#[test]
fn insertions_preserve_old_order_and_refuse_each_seed() {
    let before = piece("[2, 'first'],\n[3, 'second'],\n");
    let inserted =
        piece("[4, 'before'],\n[2, 'first'],\n[5, 'between'],\n[3, 'second'],\n[6, 'after'],\n");
    transition(&before, &inserted).unwrap();
    for seed in [
        before.replace("2, 'first'", "4, 'first'"),
        before.replace("'first'", "'edited'"),
        piece("[3, 'second'],\n"),
        piece("[3, 'second'],\n[2, 'first'],\n"),
        piece("[2, 'first'],\n[2, 'first'],\n[3, 'second'],\n"),
        before.replace("ceiling=10", "ceiling=11"),
    ] {
        assert!(transition(&before, &seed)
            .unwrap_err()
            .contains("piece[leaf]"));
    }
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
fn a_fold_is_exact_and_isolated() {
    let before = "[[piece]]\npath='leaf'\nceiling=10\ngrow=[[2,'extension']]\n";
    let folded = "[[piece]]\npath='leaf'\nceiling=12\ngrow=[]\n";
    transition(before, folded).unwrap();
    for seed in [
        folded.replace("12", "13"),
        format!("{folded}check='changed'\n"),
        before.replace("extension", "rewritten"),
    ] {
        assert!(transition(before, &seed)
            .unwrap_err()
            .contains("piece[leaf]"));
    }
}
