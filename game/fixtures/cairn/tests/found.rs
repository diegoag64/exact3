//! What writing Cairn found in the physics, as tests. An ignored test fails today
//! and names the defect.
//!
//! `cargo test -p exact-game-cairn --test found -- --include-ignored --nocapture`
//! prints what it counted.
use exact_game_cairn::{Args, CairnGame, Piece, BALL_RADIUS, IDENTITY};
use exact_game_core::math::Vec3;
use exact_game_core::*;
use exact_game_physics_3d::{self as physics, Velocity3D};

/// The centre of the yard's floor: no other part of the yard is there.
const FLOOR: Vec3 = Vec3::new(0., -0.5, 0.);

fn send(sim: &mut Sim, kind: InputKind) {
    let at = sim.tick();
    let player = Player(0);
    sim.input(InputEvent { at, player, kind }).unwrap();
}

/// Whether a collider is a ball's that rests or rolls on the floor: its centre a
/// radius above it, no vertical speed, and slower than a metre a second.
fn rolling(w: &Read, key: physics::EntityKey) -> bool {
    let e = key.to_entity();
    let body = w.parent(e).unwrap_or(e);
    let ball = matches!(w.get::<Piece>(body).map(|p| *p), Some(Piece::Ball(_)));
    let y = w
        .get::<Transform>(body)
        .map_or(f32::MAX, |p| p.0.translation.y);
    let v = w
        .get::<Velocity3D>(body)
        .map_or([f32::MAX; 3], |v| v.linear);
    let speed = Vec3::new(v[0], v[1], v[2]).length();
    ball && (y - BALL_RADIUS).abs() < 0.01 && v[1].abs() < 0.01 && speed < 1.
}

fn floor(w: &Read, key: physics::EntityKey) -> bool {
    let at = w.get::<WorldPose>(key.to_entity()).map(|p| p.0.translation);
    at == Some(FLOOR)
}

/// The step's impacts between a ball that rests or rolls and the floor: how many,
/// and how many substeps had one.
fn rolling_on_the_floor(w: &Read) -> (usize, usize) {
    let impacts = w.resource::<physics::Impacts>();
    let mut substeps = Vec::new();
    for i in impacts.as_slice() {
        let pair = [(i.low, i.high), (i.high, i.low)];
        if pair.iter().any(|&(a, b)| rolling(w, a) && floor(w, b)) {
            substeps.push(i.substep);
        }
    }
    let count = substeps.len();
    substeps.dedup();
    (count, substeps.len())
}

/// The first ball strikes the gate's post and comes to roll on the floor; for 100
/// ticks after that its impacts with the floor are counted, a tick and a substep.
#[test]
#[ignore = "a swept ball resting or rolling on the floor reports impacts with it: here 309 in 78 of 100 ticks, at most 4 a tick and one a substep at the default 4 substeps, each charged to max_impacts, where an overrun refuses the whole step"]
fn a_swept_ball_rolling_on_the_floor_reports_no_impacts() {
    let mut sim = Sim::new::<CairnGame>(Args::default(), 1, IDENTITY).unwrap();
    send(&mut sim, InputKind::Pressed("right".into()));
    sim.step(15);
    send(&mut sim, InputKind::Released("right".into()));
    send(&mut sim, InputKind::Pressed("throw".into()));
    send(&mut sim, InputKind::Released("throw".into()));
    sim.step(200);
    let (mut on, mut ticks, mut impacts, mut substeps, mut most) = (0, 0, 0, 0, 0);
    for _ in 0..100 {
        sim.step(1);
        let w = sim.world();
        let mut ball = false;
        w.query::<(&Piece, &Transform)>()
            .for_each_entity(|e, (piece, _)| {
                ball |= matches!(piece, Piece::Ball(_))
                    && rolling(&w, physics::EntityKey::from_entity(e));
            });
        on += usize::from(ball);
        let (count, with) = rolling_on_the_floor(&w);
        ticks += usize::from(count > 0);
        impacts += count;
        substeps += with;
        most = most.max(count);
    }
    println!(
        "a ball rests or rolls on the floor in {on} of 100 ticks: {impacts} impacts with it in \
         {ticks} ticks, {substeps} substeps with one, at most {most} in a tick"
    );
    assert!(on > 0, "a ball rests or rolls on the floor");
    assert_eq!(
        impacts, 0,
        "impacts while a ball rests or rolls on the floor"
    );
}
