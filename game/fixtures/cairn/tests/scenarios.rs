//! Cairn's scenarios: a straight throw clears the plinth; three throws into the
//! gate's post spend the balls with the cairn standing, once all has come to
//! rest; and the first ball strikes the thin post, which the sweep reports as an
//! impact between that ball and that post, and stays on the near side. Each seed
//! is a rule broken in the game, and the scenario that covers the rule refuses it.
use exact_game_cairn::{
    Args, Cairn, CairnGame, Phase, Piece, Seeded, IDENTITY, POST_X, POST_Z, STRIKE,
};
use exact_game_core::*;
use exact_game_physics_3d::{self as physics, Velocity3D, FLAG_ASLEEP};
use exact_game_scenario::{
    Condition, ConditionValue, Expect, PlayerStart, Scenario, Start, Status, Step,
};

fn run(read: &Read) -> Cairn {
    *read.resource::<Cairn>()
}

fn won(read: &Read) -> ConditionValue {
    let run = run(read);
    ConditionValue::new(
        run.phase == Phase::Won && run.thrown == 1,
        format!("{run:?}"),
    )
}

fn throwing(read: &Read) -> ConditionValue {
    let run = run(read);
    ConditionValue::new(
        run.phase == Phase::Throwing && run.standing == 3,
        format!("{run:?}"),
    )
}

fn spent(read: &Read) -> ConditionValue {
    let run = run(read);
    ConditionValue::new(run.phase == Phase::Spent, format!("{run:?}"))
}

/// Spent with all three stones standing and every body asleep.
fn spent_at_rest(read: &Read) -> ConditionValue {
    let run = run(read);
    let mut awake = 0;
    read.query::<(&Piece, &Velocity3D)>()
        .for_each(|(_, v)| awake += usize::from(v.flags & FLAG_ASLEEP == 0));
    let holds = run.phase == Phase::Spent && run.standing == 3 && awake == 0;
    ConditionValue::new(holds, format!("{awake} awake, {run:?}"))
}

/// What a collider is: one of the gate's two posts (a part of the yard at a post's
/// place), the first ball's (a part whose body is `Ball(0)`), or neither.
#[derive(Debug, PartialEq)]
enum Part {
    Post,
    FirstBall,
    Other,
}

fn part(read: &Read, key: physics::EntityKey) -> Part {
    let e = key.to_entity();
    let body = read.parent(e).unwrap_or(e);
    if read.get::<Piece>(body).map(|p| *p) == Some(Piece::Ball(0)) {
        return Part::FirstBall;
    }
    let at = read.get::<WorldPose>(e).map(|p| p.0.translation);
    match at {
        Some(t) if read.get::<Piece>(body).is_none() && t.x.abs() == POST_X && t.z == POST_Z => {
            Part::Post
        }
        _ => Part::Other,
    }
}

/// At this tick the sweep reported an impact between the first ball and a post,
/// above the strike's impulse.
fn first_ball_strikes_the_post(read: &Read) -> ConditionValue {
    let impacts = read.resource::<physics::Impacts>();
    let seen: Vec<_> = impacts
        .as_slice()
        .iter()
        .map(|i| (part(read, i.low), part(read, i.high), i.impulse))
        .collect();
    let holds = seen.iter().any(|(low, high, impulse)| {
        let pair = [low, high];
        *impulse > STRIKE && pair.contains(&&Part::Post) && pair.contains(&&Part::FirstBall)
    });
    ConditionValue::new(holds, format!("impacts {seen:?}, {:?}", run(read)))
}

/// The first ball still exists, on the launcher's side of the gate.
fn first_ball_held(read: &Read) -> ConditionValue {
    let mut at = None;
    read.query::<(&Piece, &Transform)>()
        .for_each(|(piece, pose)| {
            if *piece == Piece::Ball(0) {
                at = Some(pose.0.translation);
            }
        });
    let holds = at.is_some_and(|t| t.z > POST_Z);
    ConditionValue::new(holds, format!("the first ball at {at:?}"))
}

fn start(seeded: Seeded) -> Start {
    let args = Args {
        seeded,
        ..Args::default()
    };
    Start::new(&args, 1, IDENTITY).player(PlayerStart::new(Player(0), &["left", "right", "throw"]))
}

/// Turn right onto the post's line: 15 ticks at the launcher's rate.
fn onto_the_post(scenario: Scenario) -> Scenario {
    scenario.step(Step::hold(Player(0), "right", 15))
}

pub fn clearing(seeded: Seeded) -> Scenario {
    Scenario::new("a straight throw clears the plinth", start(seeded))
        .step(Step::advance(30))
        .expect(Expect::world(Condition::new("the cairn stands", throwing)))
        .step(Step::press(Player(0), "throw"))
        .step(Step::wait(Condition::new("won", won), 300))
        .step(Step::save_load())
        .step(Step::rollback(10))
        .step(Step::record_replay())
        .expect(Expect::world(Condition::new("won with one ball", won)))
}

pub fn spending(seeded: Seeded) -> Scenario {
    let mut scenario = onto_the_post(Scenario::new(
        "three throws into the post spend the balls",
        start(seeded),
    ));
    for _ in 0..3 {
        scenario = scenario
            .step(Step::press(Player(0), "throw"))
            .step(Step::advance(45));
    }
    scenario
        .expect(Expect::world(Condition::new("the cairn stands", throwing)))
        .step(Step::wait(Condition::new("spent", spent), 900))
        .expect(Expect::world(Condition::new(
            "spent at rest",
            spent_at_rest,
        )))
}

pub fn striking(seeded: Seeded) -> Scenario {
    onto_the_post(Scenario::new(
        "the first ball strikes the thin post and stays",
        start(seeded),
    ))
    .step(Step::press(Player(0), "throw"))
    .step(Step::wait(
        Condition::new("the first ball strikes a post", first_ball_strikes_the_post),
        30,
    ))
    .step(Step::advance(60))
    .expect(Expect::world(Condition::new(
        "the first ball is held on the near side",
        first_ball_held,
    )))
}

#[test]
fn the_scenarios_pass() {
    for scenario in [
        clearing(Seeded::None),
        spending(Seeded::None),
        striking(Seeded::None),
    ] {
        scenario.run::<CairnGame>().assert();
    }
}

fn first_failure(scenario: Scenario) -> (String, String) {
    let report = scenario.run::<CairnGame>();
    let line = report.lines().iter().find(|l| l.status != Status::Passed);
    let line = line.expect("the seed must fail a line");
    (line.text.clone(), line.seen.clone())
}

#[test]
fn seeded_unswept_balls_are_refused_by_the_striking_scenario() {
    let (line, seen) = first_failure(striking(Seeded::Unswept));
    assert!(
        line.contains("the first ball strikes a post"),
        "{line}: {seen}"
    );
    assert!(
        seen.contains("impacts []") && seen.contains("strikes: 0,"),
        "{seen}"
    );
}

/// The nearest the first ball comes to the far end in the 40 ticks after a throw
/// turned `turn` ticks toward `side`.
fn nearest_far(seeded: Seeded, side: &str, turn: u64) -> f32 {
    let args = Args {
        seeded,
        ..Args::default()
    };
    let mut sim = Sim::new::<CairnGame>(args, 1, IDENTITY).unwrap();
    let send = |sim: &mut Sim, kind: InputKind| {
        let at = sim.tick();
        let player = Player(0);
        sim.input(InputEvent { at, player, kind }).unwrap();
    };
    send(&mut sim, InputKind::Pressed(side.into()));
    sim.step(turn);
    send(&mut sim, InputKind::Released(side.into()));
    send(&mut sim, InputKind::Pressed("throw".into()));
    let mut nearest = f32::MAX;
    for _ in 0..40 {
        sim.step(1);
        sim.world()
            .query::<(&Piece, &Transform)>()
            .for_each(|(piece, pose)| {
                if *piece == Piece::Ball(0) {
                    nearest = nearest.min(pose.0.translation.z);
                }
            });
    }
    nearest
}

/// At the throw's speed a ball moves 0.1 m a substep, under the 0.52 m in which it
/// overlaps a post, so the post stops an unswept ball too: the sweep is what reports
/// the impact, not what keeps the ball on the near side. Over every turn that
/// brings a throw near either post (11 to 21 ticks, each way), no ball is held only
/// because it is swept; from 14 to 17 the post holds it either way.
#[test]
fn no_throw_is_held_by_a_post_only_because_it_is_swept() {
    for side in ["right", "left"] {
        for turn in 11..22 {
            let swept = nearest_far(Seeded::None, side, turn);
            let unswept = nearest_far(Seeded::Unswept, side, turn);
            let (held, held_unswept) = (swept > POST_Z, unswept > POST_Z);
            assert!(
                !(held && !held_unswept),
                "{side} {turn}: held only when swept ({swept} against {unswept})"
            );
            if (14..18).contains(&turn) {
                assert!(held && held_unswept, "{side} {turn}: {swept}, {unswept}");
            }
        }
    }
}

#[test]
fn seeded_unwatched_plinth_is_refused_by_the_spending_scenario() {
    let (line, seen) = first_failure(spending(Seeded::PlinthUnwatched));
    assert!(line.contains("the cairn stands"), "{line}: {seen}");
    assert!(seen.contains("phase: Won"), "{seen}");
}
