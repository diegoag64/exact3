//! Clock thresholds preserve both words across the presentation boundary.
use super::*;

fn wide_clock(seed: bool, outside: bool) -> bool {
    let mut sim = harness();
    let edge = (1u64 << 32) + 1;
    let threshold = Tick(if seed { edge as u32 as u64 } else { edge });
    let mut correct = true;
    for tick in [edge - 2, edge - 1, edge, edge + 1] {
        sim.sim.world.tick = tick;
        drive(&mut sim, |w, p, _| {
            let captured = outside.then(|| w.before(threshold));
            p.global(|out| {
                out.instance("wide clock").look(Seen(u32::from(
                    captured.unwrap_or_else(|| w.before(threshold)),
                )));
            });
        });
        let actual = sim.looks.instances::<Seen>().next().unwrap().1;
        correct &= *actual == Seen(u32::from(tick < edge));
    }
    correct
}
#[test]
fn a_threshold_crosses_the_clock_word_boundary() {
    for outside in [false, true] {
        assert!(wide_clock(false, outside));
        assert!(
            !wide_clock(true, outside),
            "the truncated threshold was accepted"
        );
    }
}
