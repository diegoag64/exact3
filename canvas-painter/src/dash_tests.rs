use super::*;

#[test]
fn seeded_dash_phase_restarts_each_subpath_not_each_line() {
    let contours = || {
        vec![
            Contour {
                points: vec![[0., 0.], [5., 0.], [10., 0.]],
                closed: false
            };
            2
        ]
    };
    let dash = Dash::new([4., 2.].into_iter()).unwrap();
    let check = |result: Cuts| {
        result.runs.len() == 4
            && result.runs.chunks_exact(2).all(|pair| {
                pair[0].points == [[0., 0.], [3., 0.]] && pair[1].points == [[5., 0.], [9., 0.]]
            })
    };
    assert!(check(
        dash.cut(contours(), 1., false, &mut Allowance::unlimited())
            .unwrap()
    ));
    assert!(!check(
        dash.cut(contours(), 0., false, &mut Allowance::unlimited())
            .unwrap()
    ));
}

#[cfg(debug_assertions)]
#[test]
fn seeded_dash_event_count_is_bounded_by_intervals() {
    for n in [64, 512] {
        let now = std::time::Instant::now();
        let dash = Dash::new([2., 2.].into_iter()).unwrap();
        let run = |events| events <= (n / 2) + 1;
        let contour = Contour {
            points: vec![[0., 0.], [n as f32, 0.]],
            closed: false,
        };
        let cut = dash
            .cut(
                vec![contour.clone()],
                0.,
                false,
                &mut Allowance::unlimited(),
            )
            .unwrap();
        assert!(run(cut.events));
        let duplicate = dash
            .cut(
                vec![contour.clone(), contour],
                0.,
                false,
                &mut Allowance::unlimited(),
            )
            .unwrap();
        assert!(!run(duplicate.events));
        eprintln!(
            "dash length={n} events={} wall={:?}",
            cut.events,
            now.elapsed()
        );
    }
}

#[test]
fn seeded_a_closed_dash_covering_the_seam_keeps_its_closing_join() {
    let square = || {
        vec![Contour {
            points: vec![[16., 12.], [38., 12.], [38., 38.], [16., 38.]],
            closed: true,
        }]
    };
    let dash = Dash::new([200., 4.].into_iter()).unwrap();
    let check = |cut: &Cuts| cut.runs.len() == 1 && cut.runs[0].closed;
    let cut = dash
        .cut(square(), 0., false, &mut Allowance::unlimited())
        .unwrap();
    assert!(check(&cut), "{:?}", cut.runs);
    // The open polyline the seam used to leave at offset zero.
    let open = Cuts {
        runs: vec![Contour {
            points: square()[0].points.clone(),
            closed: false,
        }],
        ..Cuts::default()
    };
    assert!(!check(&open));
    // An off interval at the seam leaves it open.
    let gap = Dash::new([86., 4.].into_iter()).unwrap();
    let cut = gap
        .cut(square(), 0., false, &mut Allowance::unlimited())
        .unwrap();
    assert!(!cut.runs.iter().any(|r| r.closed));
}
