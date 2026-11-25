use crate as exact_runner;

fn verify_timer_index(runner: &exact_runner::Runner<cases::ClockSource>) -> Result<(), String> {
    runner.verify_timer_index()
}

#[path = "../../../tests/scheduled_step/cases.rs"]
mod cases;

pub(super) use cases::ClockSource;

#[test]
fn the_rebuild_refuses_both_missing_updates() {
    use super::AgendaSeed;

    for (cutoff, start, end, stale) in [(20.0, 15.0, 20.0, 25.0), (100.0, 50.0, 100.0, 60.0)] {
        let completion = cases::live_rekey(cutoff, start, end, |runner| {
            runner.clock.timer_visits.seed = AgendaSeed::SkipCompletionRekey;
        })
        .unwrap_err();
        assert!(
            completion
                .starts_with("after live keyed repeat completion: timer index group 0 entry "),
            "{completion}"
        );
        assert!(
            completion.contains(&format!("indexed [Key {{ at: {stale:.1}")),
            "{completion}"
        );
        assert!(
            completion.contains(&format!("rebuilt [Key {{ at: {:.1}", end + 10.0)),
            "{completion}"
        );
        println!("refused completion rekey seed: {completion}");
    }
    let carried = cases::carried_one_shot(|runner| {
        runner.clock.timer_visits.seed = AgendaSeed::SkipCarriedRekey;
    })
    .unwrap_err();
    assert!(
        carried.starts_with("after rebooting spent one-shot: timer index group 0 entry 1:"),
        "{carried}"
    );
    assert!(
        carried.contains("at: 20.0") && carried.contains("at: inf"),
        "{carried}"
    );
    println!("refused carried rekey seed: {carried}");
}
