use super::*;

#[test]
fn zero_inert_work_matches_a_covering_sheet() {
    let mut measured = None;
    for rows in [8, 512] {
        let work = std::cell::Cell::new([0; 3]);
        let visits = [(1, "/".into()), (2, "/sheet".into())];
        let facts = Facts {
            visits: &visits,
            work: Some(&work),
            ..Facts::default()
        };
        let mut kernel = scene(rows);
        let [page, sheet] = [4 + rows, 5 + rows];
        kernel
            .apply(
                0,
                2,
                &[
                    create(page, NodeType::View),
                    create(sheet, NodeType::View),
                    prop(1, PropId::NavigationBack, "back"),
                    prop(page, PropId::NavigationKey, "1"),
                    prop(sheet, PropId::NavigationKey, "2"),
                    prop(sheet, PropId::NavigationPresentation, "modal"),
                    children(1, [page, sheet]),
                    children(page, 4..page),
                    children(sheet, [BUTTON, FIELD]),
                ],
            )
            .unwrap();
        let start = std::time::Instant::now();
        let mut subject = Subject::new(kernel, &facts);
        let cold = work.replace([0; 3]);
        let cold_time = start.elapsed();
        let start = std::time::Instant::now();
        assert!(subject.press(&facts).is_ok());
        let press = work.replace([0; 3]);
        let press_time = start.elapsed();
        let start = std::time::Instant::now();
        assert!(subject
            .host
            .shown(
                subject.stamp.revision,
                subject.field.generation,
                Event::Text {
                    node: FIELD,
                    text: "x".into()
                },
                &subject.kernel,
                &facts,
            )
            .is_ok());
        let edit = work.replace([0; 3]);
        let edit_time = start.elapsed();
        let start = std::time::Instant::now();
        assert!(matches!(
            subject.observe(&facts),
            Ok(Some(Event::Text { .. }))
        ));
        let observed = work.replace([0; 3]);
        let observed_time = start.elapsed();
        assert_eq!(subject.host.acknowledge(subject.stamp), Verdict::Accepted);
        subject.apply_with(3, &[prop(FIELD, PropId::Value, "x")], &facts);
        work.set([0; 3]);
        let start = std::time::Instant::now();
        let delta = subject.host.next(&subject.kernel, &facts).unwrap().unwrap();
        let warm = work.get();
        let warm_time = start.elapsed();
        assert_eq!(delta.header.whole, 0);
        assert_eq!(cold[1], 5 + rows as usize);
        assert_eq!([press[1], edit[1], warm[1]], [0, 0, 1]);
        #[cfg(exact_native)]
        assert_eq!(
            [cold, press, edit, observed, warm],
            [
                [rows as usize + 22, 5 + rows as usize, 0],
                [43, 0, 0],
                [43, 0, 0],
                [16, 0, 0],
                [1, 1, 0]
            ],
        );
        assert_eq!(
            *measured.get_or_insert((press, edit, warm)),
            (press, edit, warm)
        );
        eprintln!("{rows} rows: cold {cold:?} {cold_time:?}, press {press:?} {press_time:?}, edit {edit:?} {edit_time:?}, value {observed:?} {observed_time:?}, delta {warm:?} {warm_time:?}");
    }
}

#[test]
fn scroll_coverage_reads_stay_on_the_target_ancestry() {
    for rows in [8, 512] {
        for routed in [None, Some(false), Some(true)] {
            scroll_ancestry_work(rows, routed, Facts::default().input_seed);
        }
    }
}

#[test]
#[should_panic(expected = "scroll admission reads only its target ancestry")]
fn rebuilding_coverage_on_scroll_fails_the_ancestry_bound() {
    scroll_ancestry_work(512, Some(false), Facts::REBUILD_BINDINGS);
}

fn scroll_ancestry_work(rows: Node, routed: Option<bool>, seed: exact_scene::InputSeed) {
    let mut kernel = scene(rows);
    let [page, sheet, scroller] = [rows + 4, rows + 5, rows + 6];
    let mut ops = vec![
        create(page, NodeType::View),
        create(sheet, NodeType::View),
        create(scroller, NodeType::ScrollView),
        children(1, [page, sheet]),
        children(page, 2..page),
        children(sheet, [scroller]),
    ];
    let mut visits = vec![];
    if routed.is_some() {
        ops.extend([
            prop(1, PropId::Inert, true),
            prop(1, PropId::NavigationBack, "back"),
            prop(page, PropId::NavigationKey, "1"),
            prop(sheet, PropId::NavigationKey, "2"),
            prop(sheet, PropId::NavigationPresentation, "modal"),
        ]);
        visits.extend((3..u64::from(rows + 3)).map(|visit| (visit, "/pending".into())));
        visits.extend([(1, "/".into()), (2, "/sheet".into())]);
    }
    kernel.apply(0, 2, &ops).unwrap();
    let facts = Facts {
        visits: &visits,
        ..Facts::default()
    };
    let mut host = Host::unrouted(1, exact_engine_host::RECEIPTS).unwrap();
    if routed == Some(true) {
        host.select_input_bindings();
    }
    host.select_scroll_admission(routed.is_some());
    host.retain_with(&kernel, &facts);

    let count = std::cell::Cell::new([0; 3]);
    let counted = Facts {
        work: Some(&count),
        input_seed: seed,
        ..facts
    };
    let start = std::time::Instant::now();
    let posted = host.scroll_input(scroller, &kernel, &counted);
    let posted_reads = count.replace([0; 3]);
    let posted_time = start.elapsed();
    assert!(posted, "the mounted scroller is active");
    assert!(
        posted_reads[0] <= 32 && posted_reads[1..] == [0, 0],
        "scroll admission reads only its target ancestry: {posted_reads:?}"
    );

    let stamp = publish(&mut host, &kernel, &facts);
    let mut observed = Observation::new(
        stamp.session,
        stamp.revision,
        stamp.generation,
        scroller,
        kernel.node(scroller).unwrap().key.generation,
        1,
        Observed::Scroll as u32,
        Phase::Changed as u32,
    );
    observed.value_count = 2;
    let start = std::time::Instant::now();
    assert!(matches!(
        host.observed(observed, b"10", &kernel, &counted),
        Ok(Some(Event::Scroll { .. }))
    ));
    let observed_reads = count.get();
    assert!(
        observed_reads[0] <= 64 && observed_reads[1..] == [0, 0],
        "observed scroll reads its held record and live ancestry: {observed_reads:?}"
    );
    eprintln!("{rows} rows, {routed:?} router: posted {posted_reads:?} {posted_time:?}, observed {observed_reads:?} {:?}", start.elapsed());
}
