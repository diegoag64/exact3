//! Rolling resistance (LLP 1188 D2), against its closed form. A ball rolling
//! on a level floor with arm `d` decelerates at `d g / (r (1 + I / (m r^2)))`
//! (`ROLL_FACTOR` is `1 / (1 + I / (m r^2))`) and stops after `v^2 / (2 a)`;
//! without the row it rolls on.
use super::*;

/// A world that registers the rolling resistance column.
struct Rolling;
impl Game for Rolling {
    type Args = ();
    fn registration() -> Registration {
        register_rolling(Registration::new())
    }
    fn setup(w: &mut World, _: &()) {
        initialize(w, Some(limits()));
    }
    fn tick(w: &mut World, _: &exact_game_core::Input, _: &()) {
        step(w).unwrap();
    }
}

pub(super) fn rolling_scene() -> Sim {
    Sim::new::<Rolling>((), 0, exact_game_core::Identity::default()).unwrap()
}

const RADIUS: f32 = 0.5;
const SPEED: f32 = 2.;
const ARM: f32 = 0.05;

/// The distance a rolling ball travels in `ticks`, and whether it is asleep.
fn roll(arm: Option<f32>, ticks: usize, seed: bool) -> (f64, bool) {
    let mut sim = rolling_scene();
    let ball = sim.edit(|w| {
        w.capability_mut::<Tier>().state.2.roll_seed = seed;
        gravity(w);
        floor(w);
        let ball = body(w, 0., RADIUS, MotionKind::DYNAMIC, circle(RADIUS));
        rolling_mass(w, ball, RADIUS);
        set(w, ball, rolling_velocity(SPEED, RADIUS));
        if let Some(arm) = arm {
            w.insert(ball, RollingResistance { arm });
        }
        ball
    });
    sim.step(ticks as _);
    let x = sim.world().require::<Transform>(ball).0.translation.x;
    let asleep = sim.world().require::<Velocity>(ball).flags & FLAG_ASLEEP != 0;
    (f64::from(x), asleep)
}

fn closed_form() -> (f64, usize) {
    let a = f64::from(ROLL_FACTOR) * f64::from(ARM) * 10. / f64::from(RADIUS);
    let v = f64::from(SPEED);
    let ticks = (v / a * 60.).ceil() as usize;
    (v * v / (2. * a), ticks)
}

#[test]
fn a_ball_with_rolling_resistance_stops_where_the_closed_form_says() {
    let (distance, ticks) = closed_form();
    let (travelled, _) = roll(Some(ARM), ticks + 10, false);
    let error = (travelled - distance).abs() / distance;
    println!("rolled {travelled:.4} of {distance:.4} in {ticks} ticks: error {error:.4}");
    assert!(error < 0.01, "rolled {travelled}, closed form {distance}");
    let (rested, asleep) = roll(Some(ARM), ticks + 90, false);
    assert!(asleep, "the stopped ball sleeps");
    assert!(
        (rested - travelled).abs() < 1e-3,
        "{rested} after stopping at {travelled}"
    );
    let (free, _) = roll(None, ticks, false);
    assert!(
        free > 1.9 * distance,
        "without the row the ball rolls on: {free}"
    );
}

/// Seed: a resistance not bounded by the normal impulse stops the ball at once.
#[test]
fn unbounded_rolling_resistance_is_refused() {
    let (distance, ticks) = closed_form();
    let (travelled, _) = roll(Some(ARM), ticks + 10, true);
    assert!(
        (travelled - distance).abs() / distance >= 0.01,
        "{travelled}"
    );
}

/// The column saves and loads with the world, an edit of it is owed across a
/// save, and writing the arm a part has wakes nothing.
#[test]
fn rolling_resistance_continues_after_a_load_and_an_identical_write_wakes_nothing() {
    let mut sim = rolling_scene();
    let ball = sim.edit(|w| {
        gravity(w);
        floor(w);
        let ball = body(w, 0., RADIUS, MotionKind::DYNAMIC, circle(RADIUS));
        rolling_mass(w, ball, RADIUS);
        set(w, ball, rolling_velocity(SPEED, RADIUS));
        ball
    });
    sim.step(20);
    sim.edit(|w| w.insert(ball, RollingResistance { arm: ARM }));
    let mut loaded = Sim::load::<Rolling>(&sim.save()).unwrap();
    sim.step(60);
    loaded.step(60);
    assert_eq!(sim.save(), loaded.save());
    let (_, ticks) = closed_form();
    sim.step(ticks as _);
    assert!(sim.world().require::<Velocity>(ball).flags & FLAG_ASLEEP != 0);
    sim.edit(|w| w.insert(ball, RollingResistance { arm: ARM }));
    sim.step(1);
    assert!(
        sim.world().require::<Velocity>(ball).flags & FLAG_ASLEEP != 0,
        "the same arm wakes nothing"
    );
}

/// A tether pulls a rolling ball up in a later pass of a step that relaxes
/// nothing, unloading the contact the pass before loaded. The angular impulse the contact spends against
/// rolling stays within the arm times the normal impulse it ends the substep
/// with.
#[test]
fn rolling_resistance_stays_within_the_load_a_later_pass_leaves() {
    let mut sim = rolling_scene();
    sim.edit(|w| {
        gravity(w);
        floor(w);
        {
            let mut c = w.resource_mut::<PhysicsConfig>();
            c.relaxation_iterations = 0;
            c.velocity_iterations = 4;
        }
        w.resource_mut::<Limits>().max_iterations = 4;
        let anchor = body(w, 0., 3., MotionKind::STATIC, circle(0.1));
        let ball = body(w, 0., RADIUS, MotionKind::DYNAMIC, circle(RADIUS));
        rolling_mass(w, ball, RADIUS);
        set(w, ball, rolling_velocity(SPEED, RADIUS));
        w.insert(ball, RollingResistance { arm: ARM });
        let tether = w.spawn(());
        set(
            w,
            tether,
            Joint {
                endpoints: [anchor, ball].map(EntityKey::from_entity),
                rest_length: 2.3,
                hertz: 1.,
                damping_ratio: 0.,
                ..Default::default()
            },
        );
    });
    let mut worst = 0f32;
    let mut rolled = 0;
    for _ in 0..30 {
        sim.step(1);
        let (excess, rows) = rolled_beyond_load(&mut sim);
        worst = worst.max(excess);
        rolled += rows;
    }
    println!("rolling beyond its final load: {worst:e} over {rolled} rows");
    assert!(rolled >= 30, "{rolled} rolling rows");
    assert!(
        worst <= 1e-9,
        "rolling impulse {worst} beyond the arm times the load"
    );
}

/// Where a resisting ball and a tethered ball without resistance end, each
/// alone or together, on two floors. The tethered ball is spawned before the
/// resisting ball, so its island sorts first, but after the resisting ball's
/// floor, so its contact row is gathered second; its joint row is gathered
/// after every contact row. The solve order moves both contact rows.
fn two_islands(resisting: bool, tethered: bool, ticks: usize, seed: bool) -> [Option<f64>; 2] {
    let mut sim = rolling_scene();
    let balls = sim.edit(|w| {
        w.capability_mut::<Tier>().state.2.order_seed = seed;
        gravity(w);
        body(w, 5., -0.5, MotionKind::STATIC, block(10., 0.5));
        let other = tethered.then(|| {
            let ball = body(w, -20., RADIUS, MotionKind::DYNAMIC, circle(RADIUS));
            rolling_mass(w, ball, RADIUS);
            set(w, ball, rolling_velocity(-SPEED, RADIUS));
            let anchor = body(w, -20., 3., MotionKind::STATIC, circle(0.1));
            let tether = w.spawn(());
            set(
                w,
                tether,
                Joint {
                    endpoints: [anchor, ball].map(EntityKey::from_entity),
                    rest_length: 3.,
                    hertz: 1.,
                    damping_ratio: 0.,
                    ..Default::default()
                },
            );
            ball
        });
        let ball = resisting.then(|| {
            let ball = body(w, 0., RADIUS, MotionKind::DYNAMIC, circle(RADIUS));
            rolling_mass(w, ball, RADIUS);
            set(w, ball, rolling_velocity(SPEED, RADIUS));
            w.insert(ball, RollingResistance { arm: ARM });
            ball
        });
        body(w, -20., -0.5, MotionKind::STATIC, block(10., 0.5));
        [ball, other]
    });
    sim.step(ticks as _);
    balls.map(|b| b.map(|b| f64::from(sim.world().require::<Transform>(b).0.translation.x)))
}

/// The resisting ball's end alone, and both balls' ends together and alone.
fn islands_apart(seed: bool) -> ([f64; 2], [f64; 2]) {
    let (_, ticks) = closed_form();
    let [Some(alone), None] = two_islands(true, false, ticks + 10, seed) else {
        unreachable!()
    };
    let [None, Some(free)] = two_islands(false, true, ticks + 10, seed) else {
        unreachable!()
    };
    let [Some(ball), Some(other)] = two_islands(true, true, ticks + 10, seed) else {
        unreachable!()
    };
    println!("resisting ball {ball} (alone {alone}); tethered ball {other} (alone {free})");
    ([ball, other], [alone, free])
}

/// The solver orders rows by island; each contact keeps its own resistance
/// through that order. The resisting ball stops where it stops alone, at the
/// closed form, and the ball without resistance moves as it moves alone.
#[test]
fn rolling_resistance_stays_with_its_contact_when_another_island_sorts_first() {
    let (distance, _) = closed_form();
    let ([ball, other], [alone, free]) = islands_apart(false);
    assert!((alone - distance).abs() / distance < 0.01, "{alone}");
    assert_eq!(
        ball, alone,
        "the resisting ball's stop moves with another island"
    );
    assert_eq!(other, free, "a ball without resistance takes another's");
}

/// Seed: a row that reads the roll at its solve position gives the resisting
/// ball's resistance to the other island, which both comparisons refuse.
#[test]
fn rolling_read_by_solve_position_is_refused() {
    let ([ball, other], [alone, free]) = islands_apart(true);
    assert_ne!(ball, alone);
    assert_ne!(other, free);
}
