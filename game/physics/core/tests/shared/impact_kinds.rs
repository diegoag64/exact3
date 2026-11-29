//! What an impact is (LLP 1188 D7): a swept pair that was open and closes
//! faster than the impact speed is one; a pair resting within the slop, or
//! rolling and sliding on it, is a contact and publishes none.
use super::*;

/// Impacts published by each of `ticks` ticks of a swept unit ball, its
/// centre at `height` over a floor, moving at `speed` along X.
fn impacts(height: f32, speed: f32, ticks: usize) -> Vec<usize> {
    seeded_impacts(height, speed, ticks, SupportFault::None)
}

fn seeded_impacts(height: f32, speed: f32, ticks: usize, fault: SupportFault) -> Vec<usize> {
    let mut sim = scene();
    let ball = sim.edit(|w| {
        arm(w, fault);
        gravity(w);
        w.resource_mut::<Limits>().max_impacts = 8192;
        floor(w);
        let ball = body(w, 0., height, MotionKind::DYNAMIC, circle(0.5));
        select_sweep(w, ball, true);
        rolling_mass(w, ball, 0.5);
        velocity(w, ball, speed, 0.);
        ball
    });
    let mut counts = Vec::new();
    for _ in 0..ticks {
        sim.step(1);
        counts.push(sim.world().resource::<Impacts>().as_slice().len());
    }
    let _ = ball;
    counts
}

fn summary(counts: &[usize]) -> (usize, usize) {
    (
        counts.iter().sum(),
        counts.iter().filter(|&&n| n > 0).count(),
    )
}

#[test]
fn a_resting_or_rolling_swept_ball_reports_no_impact() {
    for (name, height, speed) in [("resting", 0.5, 0.), ("rolling", 0.5, 2.)] {
        let counts = impacts(height, speed, 100);
        let (total, ticks) = summary(&counts);
        println!("{name}: {total} impacts in {ticks} of 100 ticks");
        assert_eq!(total, 0, "{name}: {total} impacts in {ticks} of 100 ticks");
    }
}

#[test]
fn a_landing_swept_ball_reports_its_landing_alone() {
    let counts = impacts(2., 2., 100);
    let (total, ticks) = summary(&counts);
    let first = counts.iter().position(|&n| n > 0);
    println!("landing: {total} impacts in {ticks} of 100 ticks, first {first:?}");
    let first = first.expect("the landing is an impact");
    assert_eq!(total, 1, "landing: {counts:?}");
    assert!(counts[first + 1..].iter().all(|&n| n == 0), "{counts:?}");
}

/// Seed: publishing every response, as before, reports the rest and the
/// roll after the landing.
#[test]
fn publishing_every_response_is_refused() {
    let fault = SupportFault::EveryResponse;
    let (total, _) = summary(&seeded_impacts(0.5, 2., 100, fault));
    assert!(
        total > 0,
        "a rolling ball under the seed reports no response"
    );
    let landing = seeded_impacts(2., 2., 100, fault);
    assert!(summary(&landing).0 > 1, "{landing:?}");
}

/// Two closures of one open pair in one tick: a ball settles on the floor
/// slower than a body may sleep, which is no strike, then a second ball
/// drives it into the floor between the sleep speed and the restitution
/// threshold, which is. The second is published.
#[test]
fn a_strike_after_a_slow_response_of_the_same_pair_is_published() {
    let mut sim = scene();
    let (floor, low) = sim.edit(|w| {
        {
            let mut c = w.resource_mut::<PhysicsConfig>();
            c.dt = 1.;
            c.contact_hertz = 0.5;
        }
        no_gravity(w);
        let floor = floor(w);
        let low = body(w, 0., 0.508, MotionKind::DYNAMIC, circle(0.5));
        let high = body(w, 0., 1.75, MotionKind::DYNAMIC, circle(0.5));
        for (e, speed) in [(low, -0.02), (high, -0.5)] {
            select_sweep(w, e, true);
            velocity(w, e, 0., speed);
        }
        (floor, low)
    });
    sim.step(1);
    let impacts = sim.world().resource::<Impacts>().as_slice().to_vec();
    let keys = |i: &Impact| [i.low, i.high];
    let pair = [floor, low].map(EntityKey::from_entity);
    let floor_hits = impacts
        .iter()
        .filter(|i| keys(i) == pair || keys(i) == [pair[1], pair[0]])
        .count();
    println!(
        "{} impacts, {floor_hits} of the low ball on the floor",
        impacts.len()
    );
    assert_eq!(impacts.len(), 2, "{impacts:?}");
    assert_eq!(floor_hits, 1, "{impacts:?}");
}

/// A ball bounces off the floor into a ball its first bounds did not reach,
/// so the step retries with that pair. The responses it reports are the
/// kept attempt's: with every response published, they are the impacts.
#[test]
fn a_retried_step_reports_the_responses_of_the_attempt_it_keeps() {
    let mut sim = scene();
    sim.edit(|w| {
        arm(w, SupportFault::EveryResponse);
        no_gravity(w);
        w.resource_mut::<Limits>().max_impacts = 64;
        let floor = floor(w);
        let ball = body(w, 0., 0.36, MotionKind::DYNAMIC, circle(0.25));
        let other = body(w, 0.45, 0.9, MotionKind::DYNAMIC, circle(0.25));
        for e in [floor, ball, other] {
            w.insert(
                e,
                Material {
                    friction: 0.,
                    restitution: 1.,
                },
            );
        }
        select_sweep(w, ball, true);
        velocity(w, ball, 30., -30.);
    });
    sim.step(1);
    let responses = sim.edit(|w| w.capability::<Tier>().state.2.ccd.responses.len());
    let impacts = sim.world().resource::<Impacts>().as_slice().len();
    println!("retried step: {responses} responses, {impacts} impacts");
    assert!(impacts >= 2, "{impacts} impacts");
    assert_eq!(responses, impacts);
}
