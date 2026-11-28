use super::*;

#[test]
fn seeded_dash_phase_restarts_each_subpath_not_each_line() {
    let contours = || {
        (0..2)
            .map(|_| Measured::polyline(&[[0., 0.], [5., 0.], [10., 0.]], false))
            .collect::<Vec<_>>()
    };
    let dash = Dash::new([4., 2.].into_iter()).unwrap();
    let check = |result: Cuts| {
        result.runs.len() == 4
            && result.runs.chunks_exact(2).all(|pair| {
                pair[0].points == [[0., 0.], [3., 0.]] && pair[1].points == [[5., 0.], [9., 0.]]
            })
    };
    assert!(check(
        dash.cut(
            contours(),
            1.,
            false,
            Transform::identity(),
            &mut Allowance::unlimited()
        )
        .unwrap()
    ));
    assert!(!check(
        dash.cut(
            contours(),
            0.,
            false,
            Transform::identity(),
            &mut Allowance::unlimited()
        )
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
        let contour = || Measured::polyline(&[[0., 0.], [n as f32, 0.]], false);
        let cut = dash
            .cut(
                vec![contour()],
                0.,
                false,
                Transform::identity(),
                &mut Allowance::unlimited(),
            )
            .unwrap();
        assert!(run(cut.events));
        let duplicate = dash
            .cut(
                vec![contour(), contour()],
                0.,
                false,
                Transform::identity(),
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
    let corners = [[16., 12.], [38., 12.], [38., 38.], [16., 38.]];
    let square = || vec![Measured::polyline(&corners, true)];
    let dash = Dash::new([200., 4.].into_iter()).unwrap();
    let check = |cut: &Cuts| cut.runs.len() == 1 && cut.runs[0].closed;
    let cut = dash
        .cut(
            square(),
            0.,
            false,
            Transform::identity(),
            &mut Allowance::unlimited(),
        )
        .unwrap();
    assert!(check(&cut), "{:?}", cut.runs);
    // The open polyline the seam used to leave at offset zero.
    let open = Cuts {
        runs: vec![Contour {
            points: corners.to_vec(),
            closed: false,
        }],
        ..Cuts::default()
    };
    assert!(!check(&open));
    // An off interval at the seam leaves it open.
    let gap = Dash::new([86., 4.].into_iter()).unwrap();
    let cut = gap
        .cut(
            square(),
            0.,
            false,
            Transform::identity(),
            &mut Allowance::unlimited(),
        )
        .unwrap();
    assert!(!cut.runs.iter().any(|r| r.closed));
}

fn cut(dash: &[f64], contour: Measured) -> Result<Cuts, Refusal> {
    Dash::new(dash.iter().copied()).unwrap().cut(
        vec![contour],
        0.,
        false,
        Transform::identity(),
        &mut Allowance::unlimited(),
    )
}

#[test]
fn seeded_a_fractional_pattern_dashes_a_short_line() {
    // 0.1 is not a binary fraction: each interval's remainder rounds.
    let line = || Measured::polyline(&[[0., 0.], [10., 0.]], false);
    let cuts = cut(&[0.1, 0.1], line()).expect("dashed, not refused");
    // Fifty dashes, and at most a sliver the sum's rounding leaves at the end.
    let runs = &cuts.runs;
    assert!(runs.len() == 50 || runs.len() == 51, "{}", runs.len());
    for (i, r) in runs.iter().enumerate() {
        let [start, end] = [r.points[0][0], r.points[r.points.len() - 1][0]];
        if i == 50 {
            assert!(10. - start < 1e-5 && end == 10., "{start}..{end}");
        } else {
            assert!((start - 0.2 * i as f32).abs() < 1e-4, "{i}: {start}");
            assert!((end - (0.2 * i as f32 + 0.1)).abs() < 1e-4, "{i}: {end}");
        }
    }
}

/// A square of side 2¹⁸ from the origin: perimeter 2²⁰, closed or open.
fn square(closed: bool) -> Measured {
    let s = (1u32 << 18) as f32;
    let mut corners = vec![[0., 0.], [s, 0.], [s, s], [0., s]];
    if !closed {
        corners.push([0., 0.]);
    }
    Measured::polyline(&corners, closed)
}

#[test]
fn seeded_an_interval_exact_short_or_past_the_perimeter_ends_where_it_says() {
    let perimeter = f64::from(1u32 << 20);
    for closed in [true, false] {
        let run = |on: f64| {
            let cuts = cut(&[on, 64.], square(closed)).unwrap();
            assert_eq!(cuts.runs.len(), 1, "{on} closed {closed}");
            let r = &cuts.runs[0];
            (r.points[r.points.len() - 1], r.closed)
        };
        // Exactly the perimeter: on at the seam, so joined when closed.
        assert_eq!(run(perimeter), ([0., 0.], closed), "closed {closed}");
        // Half a unit short: it ends half a unit before it.
        assert_eq!(run(perimeter - 0.5), ([0., 0.5], false), "closed {closed}");
        // Half a unit past: on at the seam, so a closed subpath keeps its
        // closing join; an open one ends at its end.
        assert_eq!(run(perimeter + 0.5), ([0., 0.], closed), "closed {closed}");
    }
}

/// The pinned browser's seam, read by area (`dash-ends.mjs`): on a closed
/// square of perimeter 400, an interval ending exactly at the seam after a
/// gap joins the first dash; a ten-thousandth short does not.
#[test]
fn seeded_an_interval_ending_exactly_at_the_seam_joins_as_the_browser_does() {
    let corners = [[30., 30.], [130., 30.], [130., 130.], [30., 130.]];
    for (short, joined) in [(0., true), (1e-4, false), (-1e-4, true)] {
        let square = Measured::polyline(&corners, true);
        let cuts = cut(&[100., 50., 250. - short, 1e5], square).unwrap();
        // The last dash joined to the first is one run; apart, two.
        let runs = cuts.runs.len();
        assert_eq!(runs, if joined { 1 } else { 2 }, "short by {short}");
    }
}

/// The same seam under a cap: the browser keeps the two ends apart and
/// draws a zero-length dash's cap at the seam (`dash-ends.mjs`).
#[test]
fn seeded_an_exact_seam_under_a_cap_is_two_ends_and_a_dot() {
    let corners = [[30., 30.], [130., 30.], [130., 130.], [30., 130.]];
    let dash = Dash::new([100., 50., 250., 1e5].into_iter()).unwrap();
    let capped = |caps| {
        let square = Measured::polyline(&corners, true);
        let cuts = dash
            .cut(
                vec![square],
                0.,
                caps,
                Transform::identity(),
                &mut Allowance::unlimited(),
            )
            .unwrap();
        (cuts.runs.len(), cuts.dots)
    };
    assert_eq!(capped(true), (2, vec![[30., 30.]]));
    assert_eq!(capped(false), (1, vec![]));
}
