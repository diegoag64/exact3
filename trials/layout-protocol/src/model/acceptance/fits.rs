use super::*;

#[test]
fn fits_bounds_visits_and_measures_only_the_winner() {
    for n in [8, 64] {
        for winner in [Some(0), Some(n - 1), None] {
            let root = decode(
                &json!({
                    "id": "fits", "kind": "fits", "props": {},
                    "children": (0..n).map(|i| json!({
                        "id": format!("choice-{i}"),
                        "kind": "image",
                        "props": {"size": [10, if Some(i) == winner { 6 } else { 30 }]},
                        "children": []
                    })).collect::<Vec<_>>()
                }),
                Direction::Ltr,
            );
            let context = context(&Value::Null, 0, &json!(1));
            let offer = Offer {
                axis: Axis::Inline,
                definite: 20,
                cross: Range::up_to(Some(20)),
                context,
            };
            for mode in [Mode::Development, Mode::Release] {
                let mut text = fixture_measurer();
                let mut pass = Pass::new(&root, &mut text, mode);
                let start = Instant::now();
                let fragment = pass.measure(offer).unwrap();
                let selected = winner.unwrap_or(n - 1);
                assert_eq!(fragment.children.len(), 1);
                assert_eq!(
                    fragment.children[0].fragment.node,
                    root.children[selected].id
                );
                assert_eq!(fragment.size, [20, if winner.is_some() { 6 } else { 20 }]);
                assert_eq!(
                    fragment
                        .diagnostics
                        .iter()
                        .any(|mark| mark.code == "fits-overflow"),
                    winner.is_none() && mode == Mode::Development
                );
                #[cfg(debug_assertions)]
                {
                    println!(
                        "fits {mode:?} n={n} winner={winner:?} {:?}: {:?}",
                        start.elapsed(),
                        totals(pass.work())
                    );
                    check_fits_work(&root, pass.work(), selected + 1, selected).unwrap();
                    pass.repeat_child_question = true;
                    pass.measure(offer).unwrap();
                    let refusal =
                        check_fits_work(&root, pass.work(), selected + 1, selected).unwrap_err();
                    assert!(refusal.contains("alternatives visited"));
                    println!("{refusal}");
                    pass.repeat_child_question = false;
                }
                #[cfg(not(debug_assertions))]
                let _ = start;
                let q = Evaluate {
                    inline: offer.definite,
                    block: BlockQuestion::Range(offer.cross),
                    context,
                    selection: Selection::Offered,
                };
                let actual = pass.evaluate(&root, q).unwrap();
                assert_eq!(actual.size, fragment.size.map(Some));
                assert_eq!(actual.first, Some(fragment.first));
                assert_eq!(actual.last, Some(fragment.last));
                #[cfg(debug_assertions)]
                assert_eq!(totals(pass.work())[3], 0);
                let intrinsic = pass
                    .evaluate(
                        &root,
                        Evaluate {
                            selection: Selection::Intrinsic,
                            ..q
                        },
                    )
                    .unwrap();
                assert_eq!(
                    intrinsic.size,
                    [Some(20), Some(if winner == Some(0) { 6 } else { 20 })]
                );
                #[cfg(debug_assertions)]
                assert_eq!(pass.work().at(&root).child_visits, 0);
                let ideal = pass
                    .intrinsic(
                        &root,
                        Question {
                            axis: Axis::Block,
                            kind: Kind::Ideal,
                            cross: None,
                            context,
                        },
                    )
                    .unwrap();
                assert_eq!(ideal.size, Some(if winner == Some(0) { 6 } else { 30 }));
                #[cfg(debug_assertions)]
                {
                    assert_eq!(pass.work().at(&root.children[0]).requests, 2);
                    assert_eq!(totals(pass.work()), [3, 3, 0, 0]);
                }
            }
        }
    }
}

#[cfg(debug_assertions)]
fn check_fits_work(root: &Node, work: &Work, visited: usize, selected: usize) -> Check {
    if work.at(root).child_visits != visited {
        return Err(format!(
            "fits: {} alternatives visited, expected {visited}",
            work.at(root).child_visits
        ));
    }
    for (i, child) in root.children.iter().enumerate() {
        let count = work.at(child);
        assert_eq!(count.measurements, usize::from(i == selected));
        assert_eq!(count.requests, 2 * usize::from(i < visited));
    }
    check_work(root, work, None, 9)
}
