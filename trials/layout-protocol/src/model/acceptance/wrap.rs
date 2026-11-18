use super::*;

#[test]
fn fixture_check_refuses_skipping_the_last_line_alignment() {
    check_box_seed(
        &fixture("wrap-lines"),
        "box c: actual [0,13,10,8], expected [7,13,10,8]",
        |f| f.children[2].offset[0] = 0,
    );
}

#[cfg(debug_assertions)]
fn check_partition(root: &Node, pass: &Pass<'_, '_>, limit: usize) -> Check {
    let count = pass.work().at(root).wrap_visits;
    if count > limit {
        Err(format!(
            "wrap partition visited {count} children, limit {limit}"
        ))
    } else {
        Ok(())
    }
}

#[cfg(debug_assertions)]
#[test]
fn wrap_partitions_once_before_allocating_and_measuring_each_child() {
    for count in [8, 64] {
        for baseline in [false, true] {
            let mut root = super::text::children(Axis::Inline, count, false);
            root.builtin = Builtin::Wrap(Wrap {
                line: Stack {
                    align: if baseline {
                        Align::FirstBaseline
                    } else {
                        Align::Start
                    },
                    ..Stack::default()
                },
                line_gap: 3,
                last_align: Align::End,
            });
            let input = Offer {
                axis: Axis::Inline,
                definite: 100,
                cross: Range::up_to(None),
                context: offer(&fixture("text-wrap")).context,
            };
            for mode in [Mode::Development, Mode::Release] {
                let mut text = fixture_measurer();
                let mut pass = Pass::new(&root, &mut text, mode);
                let start = Instant::now();
                let f = pass.measure(input).unwrap();
                let lines = count as Length / 2;
                assert_eq!(f.size, [100, 10 * lines + 3 * (lines - 1)]);
                for (i, child) in f.children.iter().enumerate() {
                    assert_eq!(
                        child.offset,
                        [50 * (i as Length % 2), 13 * (i as Length / 2)]
                    );
                }
                check_partition(&root, &pass, count).unwrap();
                assert_eq!(pass.work().at(&root).wrap_visits, count);
                check_work(&root, pass.work(), None, 6).unwrap();
                for child in &root.children {
                    let w = pass.work().at(child);
                    assert_eq!(
                        (w.requests, w.evaluations, w.measurements, w.text_calls),
                        (5, if baseline { 2 } else { 0 }, 1, 4)
                    );
                }
                println!("wrap {mode:?} n={count} baseline={baseline} {:?}, {:?}, {count} partition visits",
                    start.elapsed(), totals(pass.work()));

                super::baselines::check_range(&mut pass, &root, &f).unwrap();
                check_partition(&root, &pass, count).unwrap();
                assert_eq!(pass.work().at(&root).wrap_visits, count);
                assert_eq!(totals(pass.work())[3], 0);

                pass.repartition_wrap = true;
                pass.measure(input).unwrap();
                let refused = check_partition(&root, &pass, count).unwrap_err();
                assert_eq!(
                    refused,
                    format!(
                        "wrap partition visited {} children, limit {count}",
                        2 * count
                    )
                );
                println!("{refused}");
            }
        }
    }
}
