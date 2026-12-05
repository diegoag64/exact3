use super::*;

#[test]
fn a_regressing_native_target_during_rate_cap_counts_without_rebasing() {
    check_regression(false, false, |_| {});
}

#[test]
fn an_unusable_callback_does_not_hide_a_capped_timeline_regression() {
    check_regression(true, false, |_| {});
}

#[test]
#[should_panic(expected = "regression must count as an untaken callback")]
fn seeded_native_target_rebases_after_a_capped_callback() {
    check_regression(true, false, |sink| {
        sink.0.lock().unwrap().timeline.greatest = None;
    });
}

#[test]
fn restarting_updates_on_the_same_display_does_not_hide_a_regression() {
    check_regression(false, true, |_| {});
}

#[test]
#[should_panic(expected = "regression must count as an untaken callback")]
fn seeded_restart_forgets_the_greatest_target() {
    check_regression(false, true, |sink| {
        sink.0.lock().unwrap().timeline.greatest = None;
    });
}

fn check_regression(gap: bool, restart: bool, before_regression: impl FnOnce(&UpdateSink)) {
    let (mut executor, source, wake) = setup();
    executor.set_rate_cap(NonZeroU32::new(50).unwrap());
    executor.updates(true).unwrap();
    let sink = source.sink();
    let offer = |at, target: i64| {
        source.at(at);
        sink.timeline(
            sink.requested().unwrap(),
            at,
            (1, 0),
            |_| at as i64 + 1,
            |_| target * 1_000_000,
        );
    };
    offer(1, 100);
    assert!(matches!(
        executor.wait(&wake, None, 0).unwrap(),
        Wait::Update {
            target: 100_000_000,
            ..
        }
    ));
    offer(2, 110);
    let (untaken, pending) = {
        let state = sink.0.lock().unwrap();
        (state.untaken, state.pending)
    };
    assert_eq!(untaken, 0);
    assert!(pending.is_none());
    if gap {
        sink.timeline(sink.requested().unwrap(), 3, (0, 0), |_| 0, |_| 0);
        assert_eq!(sink.0.lock().unwrap().untaken, 1);
    }
    if restart {
        executor.updates(false).unwrap();
        executor.updates(true).unwrap();
        assert_eq!(source.0.borrow().ends, 1);
        let state = sink.0.lock().unwrap();
        assert_eq!((state.untaken, state.timeline.previous), (0, None));
    }
    before_regression(&sink);
    offer(4, 105);
    let (untaken, previous, pending) = {
        let state = sink.0.lock().unwrap();
        (state.untaken, state.timeline.previous, state.pending)
    };
    assert_eq!(
        untaken,
        1 + u8::from(gap),
        "regression must count as an untaken callback"
    );
    assert_eq!(previous, (!gap && !restart).then_some(110_000_000));
    assert!(pending.is_none());
    offer(5, 120);
    assert!(matches!(
        executor.wait(&wake, None, 0).unwrap(),
        Wait::Update {
            target: 120_000_000,
            period: 10_000_000,
            ..
        }
    ));
}
