//! Swept planar bodies on convex ground, judged against closed forms in
//! binary64 that share no code with the solver: the planar half of the
//! spatial tier's `swept_rest.rs`, where the rule is shared.
//!
//! - sliding, resting and stopping: circles, capsules, boxes and polygons on
//!   a slab, a ramp and a polygon, from rest to 240 units a second,
//!   frictionless or under dry friction (a planar spin would turn a body
//!   over its support, so the planar runs have none);
//! - friction tick by tick: at rest on a slope below the friction angle a
//!   body does not creep; above it, it slides at `g (sin - mu cos)`;
//! - rediscovery: a body swinging on a rigid joint into an obstacle across
//!   its circle that its straight first bounds missed;
//! - landing: a capsule laid level on a slope pivots onto its lower end on a
//!   box and on a polygon, within the slop.
//!
//! Every failing run is named with its cause, measure and tick; the unswept
//! runs are the same runs as a control and pass the same judges.
//!
#[path = "../../core/tests/shared/swept_chord.rs"]
mod chord;
mod common;
use common::*;
use exact_game_math::{Quat, Vec2};

const G: f64 = 10.;
const MU: f64 = 0.5;
const SLOP: f64 = 0.005;
const SPEEDS: [f32; 8] = [0., 0.5, 2., 6., 15., 40., 120., 240.];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Circle,
    Capsule,
    Box,
    Polygon,
}
const KINDS: [Kind; 4] = [Kind::Circle, Kind::Capsule, Kind::Box, Kind::Polygon];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Ground {
    Box,
    Polygon,
}

/// Binary64 points in the plane.
#[derive(Clone, Copy, Debug)]
struct D2(f64, f64);
impl D2 {
    fn of(v: Vec3) -> Self {
        D2(v.x.into(), v.y.into())
    }
    fn dot(self, o: D2) -> f64 {
        self.0 * o.0 + self.1 * o.1
    }
    fn sub(self, o: D2) -> D2 {
        D2(self.0 - o.0, self.1 - o.1)
    }
    fn scale(self, s: f64) -> D2 {
        D2(self.0 * s, self.1 * s)
    }
}
fn plane(slope: f64) -> (D2, D2) {
    (D2(-slope.sin(), slope.cos()), D2(slope.cos(), slope.sin()))
}

fn turn(angle: f32) -> Quat {
    Quat::from_axis_angle(Vec3::Z, angle)
}

fn hexagon() -> Vec<Vec2> {
    (0..6)
        .map(|k| {
            let a = k as f32 * std::f32::consts::FRAC_PI_3;
            Vec2::new(0.35 * a.cos(), 0.3 * a.sin())
        })
        .collect()
}

/// The shape table: the body polygon and the ground polygon.
fn shapes(w: &mut World) {
    let h = Vec2::new(200., 0.5);
    let ground = vec![
        Vec2::new(-h.x, -h.y),
        Vec2::new(h.x, -h.y),
        Vec2::new(h.x, h.y),
        Vec2::new(-h.x, h.y),
    ];
    w.insert_resource(Shapes2D::seal(vec![hexagon(), ground], vec![]).unwrap());
}

/// The points of a body's core at `pose` and its rounding.
fn core(kind: Kind, pose: Pose) -> (Vec<D2>, f64) {
    let place = |x: f32, y: f32| D2::of(pose.transform(Vec3::new(x, y, 0.)));
    match kind {
        Kind::Circle => (vec![place(0., 0.)], 0.25),
        Kind::Capsule => (vec![place(0., -0.4), place(0., 0.4)], 0.2),
        Kind::Box => (
            [(-0.4, -0.25), (0.4, -0.25), (0.4, 0.25), (-0.4, 0.25)]
                .map(|(x, y)| place(x, y))
                .to_vec(),
            0.,
        ),
        Kind::Polygon => (hexagon().iter().map(|v| place(v.x, v.y)).collect(), 0.),
    }
}
fn rest(kind: Kind) -> f32 {
    match kind {
        Kind::Circle => 0.25,
        Kind::Capsule => 0.2,
        Kind::Box => 0.25,
        Kind::Polygon => 0.3 * (std::f32::consts::FRAC_PI_3).sin(),
    }
}
fn separation(kind: Kind, pose: Pose, n: D2) -> f64 {
    let (points, r) = core(kind, pose);
    points
        .iter()
        .map(|p| p.dot(n))
        .fold(f64::INFINITY, f64::min)
        - r
}

#[derive(Clone, Copy, PartialEq)]
enum Seed {
    None,
    Hold,
    Slip,
    Frictionless,
    Lift,
    Sink,
    Spin,
}

struct Run {
    sim: Sim,
    body: Entity,
    kind: Kind,
}
impl Run {
    fn pose(&self) -> Pose {
        self.sim.world().require::<Transform>(self.body).0
    }
    fn velocity(&self) -> (D2, f64) {
        let v = *self.sim.world().require::<Velocity2D>(self.body);
        (D2(v.linear[0].into(), v.linear[1].into()), v.angular.into())
    }
    /// Faults change the inputs of a step before its solve.
    fn step(&mut self, tick: usize, seed: Seed) {
        let e = self.body;
        if (seed == Seed::Slip && (58..=59).contains(&tick))
            || (seed == Seed::Frictionless && tick == 10)
        {
            let friction = if tick != 59 { 0. } else { MU as f32 };
            self.sim.edit(|w| {
                w.insert(
                    e,
                    Material {
                        friction,
                        restitution: 0.,
                    },
                )
            });
        }
        if seed == Seed::Hold && tick == 10 {
            self.sim
                .edit(|w| set_motion(w, e, Motion::Kinematic).unwrap());
        }
        if tick == 20 {
            self.sim.edit(|w| match seed {
                Seed::Lift | Seed::Spin => {
                    let mut v = *w.require::<Velocity2D>(e);
                    if seed == Seed::Lift {
                        v.linear[1] += 3.;
                    } else {
                        v.angular += 1.;
                    }
                    set(w, e, v);
                }
                Seed::Sink => {
                    let mut collider = *w.require::<Collider>(e);
                    collider.sensor = true;
                    w.insert(e, collider);
                }
                _ => (),
            });
        }
        self.sim.step(1);
    }
}

#[allow(clippy::too_many_arguments)]
fn place(
    w: &mut World,
    kind: Kind,
    at: Vec3,
    rotation: Quat,
    swept: bool,
    friction: f32,
    (v, spin): (Vec3, f32),
) -> Entity {
    let shape = match kind {
        Kind::Circle => circle(0.25),
        Kind::Capsule => Shape::Capsule {
            radius: 0.2,
            half_height: 0.4,
        },
        Kind::Box => block(0.4, 0.25),
        Kind::Polygon => circle(1.),
    };
    let e = body(w, 0., 0., MotionKind::DYNAMIC, shape);
    w.insert(
        e,
        Transform(Pose {
            translation: at,
            rotation,
            ..Pose::IDENTITY
        }),
    );
    if kind == Kind::Polygon {
        w.insert(
            e,
            ShapeRef {
                table_kind: 1,
                ordinal: 0,
            },
        );
    }
    w.insert(
        e,
        Material {
            friction,
            restitution: 0.,
        },
    );
    // A disc's inertia, so that rolling has its closed form.
    let inertia = if kind == Kind::Circle { 32. } else { 6. };
    set(
        w,
        e,
        MassProps2D {
            inv_mass: 1.,
            inv_inertia: inertia,
            ..Default::default()
        },
    );
    if swept {
        let mut r = *w.require::<RigidBody2D>(e);
        r.ccd_mode = CcdMode::SWEPT;
        set(w, e, r);
    }
    set(
        w,
        e,
        Velocity2D {
            linear: [v.x, v.y],
            angular: spin,
            ..Default::default()
        },
    );
    e
}

fn ground(w: &mut World, kind: Ground, slope: f32, friction: f32) -> Entity {
    let (shape, table) = match kind {
        Ground::Box => (block(200., 0.5), false),
        Ground::Polygon => (circle(1.), true),
    };
    let e = body(w, 0., 0., MotionKind::STATIC, shape);
    let r = turn(slope);
    w.insert(
        e,
        Transform(Pose {
            translation: r.rotate(Vec3::new(0., -0.5, 0.)),
            rotation: r,
            ..Pose::IDENTITY
        }),
    );
    if table {
        w.insert(
            e,
            ShapeRef {
                table_kind: 1,
                ordinal: 1,
            },
        );
    }
    w.insert(
        e,
        Material {
            friction,
            restitution: 0.,
        },
    );
    e
}

/// Failures by family, run, cause, measure (a ratio above one) and tick.
#[derive(Default)]
struct Failures(Vec<(&'static str, String, &'static str, f64, usize)>);
impl Failures {
    fn add(&mut self, family: &'static str, run: String, cause: &'static str, w: (f64, usize)) {
        if w.0 > 1. {
            self.0.push((family, run, cause, w.0, w.1));
        }
    }
    fn report(&self, compared: usize) -> String {
        let mut by = std::collections::BTreeMap::<String, usize>::new();
        for (family, run, cause, ..) in &self.0 {
            let kind = run.split_whitespace().take(2).collect::<Vec<_>>().join(" ");
            *by.entry(format!("{family} {kind} {cause}")).or_default() += 1;
        }
        let mut out = format!("{compared} runs compared, {} failures\n", self.0.len());
        for (key, n) in by {
            out += &format!("  {key}: {n}\n");
        }
        for (family, run, cause, measure, tick) in &self.0 {
            out += &format!("  ({family}, {cause}, {measure:.3}) tick {tick} {run}\n");
        }
        out
    }
    fn causes(&self) -> Vec<&'static str> {
        self.0.iter().map(|f| f.2).collect()
    }
}
fn see(w: &mut (f64, usize), ratio: f64, tick: usize) {
    if ratio > w.0 {
        *w = (ratio, tick);
    }
}

#[derive(Clone, Copy, Debug)]
struct Slide {
    kind: Kind,
    ground: Ground,
    slope: f32,
    speed: f32,
    /// Travel toward the rising direction or against it.
    back: bool,
    spin: f32,
    friction: bool,
    swept: bool,
}
const SLIDES: usize = 512;
fn slides(swept: bool) -> Vec<Slide> {
    (0..SLIDES)
        .map(|i| {
            let friction = (i / 128) % 2 == 1;
            Slide {
                kind: KINDS[i % 4],
                ground: [Ground::Box, Ground::Polygon][(i / 4) % 2],
                slope: if (i / 8).is_multiple_of(2) { 0. } else { 0.15 },
                speed: SPEEDS[(i / 16) % 8],
                back: i / 256 == 1,
                // A planar spin turns a body in the plane of its travel, over
                // its support: the planar runs have none.
                spin: 0.,
                friction,
                swept,
            }
        })
        .collect()
}
impl Slide {
    fn ticks(&self) -> usize {
        ((150. / (self.speed.max(1.) / 60.)) as usize).clamp(20, 90)
    }
    fn name(&self) -> String {
        format!(
            "{:?} {} {:?} slope {} speed {} back {} spin {} friction {}",
            self.kind,
            if self.swept { "swept" } else { "unswept" },
            self.ground,
            self.slope,
            self.speed,
            self.back,
            self.spin,
            self.friction
        )
    }
    fn run(&self) -> Run {
        let mut sim = scene();
        let friction = if self.friction { MU as f32 } else { 0. };
        let body = sim.edit(|w| {
            w.insert_resource(Gravity2D {
                acceleration: [0., -G as f32],
            });
            shapes(w);
            ground(w, self.ground, self.slope, friction);
            let r = turn(self.slope);
            let sign = if self.back { -1. } else { 1. };
            let v = r.rotate(Vec3::new(sign * self.speed, 0., 0.));
            // A capsule lies along its travel; a disc under friction rolls.
            let own = if self.kind == Kind::Capsule {
                turn(std::f32::consts::FRAC_PI_2)
            } else {
                Quat::IDENTITY
            };
            let spin = if self.kind == Kind::Circle && self.friction {
                -sign * self.speed / 0.25
            } else {
                self.spin
            };
            let at = r.rotate(Vec3::new(0., rest(self.kind), 0.));
            place(w, self.kind, at, r * own, self.swept, friction, (v, spin))
        });
        Run {
            sim,
            body,
            kind: self.kind,
        }
    }
    /// The closed form: displacement along the surface after `t` seconds.
    fn along(&self, t: f64) -> f64 {
        let s = f64::from(self.slope);
        let sign = if self.back { -1. } else { 1. };
        let v0 = f64::from(self.speed);
        // Gravity along the travel direction.
        let g = -G * s.sin() * sign;
        if !self.friction {
            return v0 * t + 0.5 * g * t * t;
        }
        if self.kind == Kind::Circle {
            return v0 * t + 0.5 * (2. / 3.) * g * t * t;
        }
        let a = g - MU * G * s.cos();
        if v0 == 0. {
            return 0.;
        }
        let stop = v0 / -a;
        if a < 0. && t > stop {
            v0 * stop + 0.5 * a * stop * stop
        } else {
            v0 * t + 0.5 * a * t * t
        }
    }
}

fn judge_slides(runs: &[Slide], seed: Seed, failures: &mut Failures) -> usize {
    for run in runs {
        let mut w = run.run();
        let start = D2::of(w.pose().translation);
        let (n, rise) = plane(f64::from(run.slope));
        let dir = rise.scale(if run.back { -1. } else { 1. });
        let (_, spin0) = w.velocity();
        let accel = G * f64::from(run.slope).sin() + if run.friction { MU * G } else { 0. };
        let [mut lag, mut deep, mut lift, mut spin] = [(0., 0); 4];
        for tick in 0..run.ticks() {
            w.step(tick, seed);
            let t = (tick + 1) as f64 / 60.;
            let p = D2::of(w.pose().translation).sub(start);
            let off = (p.dot(dir) - run.along(t)).abs();
            let tolerance = 1e-3
                + 1e-2 * (1. + f64::from(run.speed)) * t
                + accel * t / 60.
                + 0.025 * accel * t * t;
            see(&mut lag, off / tolerance, tick);
            let sep = separation(w.kind, w.pose(), n);
            see(&mut deep, -sep / (SLOP + 0.005), tick);
            see(&mut lift, sep / 0.01, tick);
            if !run.friction {
                see(&mut spin, (w.velocity().1 - spin0).abs() / 0.05, tick);
            }
        }
        for (cause, w) in [("lag", lag), ("sink", deep), ("lift", lift), ("spin", spin)] {
            failures.add("slide", run.name(), cause, w);
        }
    }
    runs.len()
}

// Each speed and friction choice is exercised on both grounds, in both
// directions, on level ground and on the ramp.
fn check_slide_coverage(runs: &[Slide], swept: bool) -> Result<(), (Kind, f32, bool, usize)> {
    for kind in KINDS {
        for speed in SPEEDS {
            for friction in [false, true] {
                let count = runs
                    .iter()
                    .filter(|r| {
                        r.kind == kind
                            && r.speed == speed
                            && r.friction == friction
                            && r.swept == swept
                    })
                    .count();
                if count != 8 {
                    return Err((kind, speed, friction, count));
                }
            }
        }
    }
    Ok(())
}

fn all_slides(swept: bool, failures: &mut Failures) -> usize {
    let runs = slides(swept);
    let compared = judge_slides(&runs, Seed::None, failures);
    assert_eq!(check_slide_coverage(&runs, swept), Ok(()));
    compared
}

#[test]
fn omitting_rolling_discs_refuses_the_generated_family() {
    let mut runs = slides(true);
    runs.retain(|run| !(run.kind == Kind::Circle && run.friction && run.speed > 6.));
    assert_eq!(
        check_slide_coverage(&runs, true),
        Err((Kind::Circle, 15., true, 0))
    );
}

const RESTING_SLOPES: [f32; 5] = [0.1, 0.25, 0.4, 0.55, 0.7];
/// Judged from the tenth tick: a body placed touching settles first.
fn judge_rests(
    swept: bool,
    only: Option<(Kind, f32)>,
    seed: Seed,
    failures: &mut Failures,
) -> usize {
    let mut compared = 0;
    for slope in RESTING_SLOPES {
        for kind in KINDS {
            for ground in [Ground::Box, Ground::Polygon] {
                if only.is_some_and(|o| o != (kind, slope))
                    || (only.is_some() && ground != Ground::Box)
                {
                    continue;
                }
                compared += 1;
                let slide = Slide {
                    kind,
                    ground,
                    slope,
                    speed: 0.,
                    back: true,
                    spin: 0.,
                    friction: true,
                    swept,
                };
                let mut w = slide.run();
                let (_, rise) = plane(f64::from(slope));
                let s = f64::from(slope);
                let a = match kind {
                    Kind::Circle => 2. / 3. * G * s.sin(),
                    _ => (G * s.sin() - MU * G * s.cos()).max(0.),
                };
                let bound = MU * G * s.cos();
                let (mut creep, mut accel) = ((0., 0), (0., 0));
                let mut settled = 0.;
                let mut last = 0.;
                let mut increment = (0., 0);
                for tick in 0..70 {
                    w.step(tick, seed);
                    let down = -w.velocity().0.dot(rise);
                    let dv = down - last;
                    last = down;
                    if tick + 1 == 10 {
                        settled = down;
                    }
                    if tick < 10 {
                        continue;
                    }
                    see(
                        &mut increment,
                        (dv - a / 60.).abs() / (0.002 + 0.06 * bound / 60.),
                        tick,
                    );
                    let t = (tick - 9) as f64 / 60.;
                    if a == 0. {
                        see(&mut creep, down.abs() / 2e-3, tick);
                    } else {
                        let error = (down - settled - a * t).abs();
                        see(&mut accel, error / (2e-3 + 0.06 * bound * t), tick);
                    }
                }
                let name = format!(
                    "{kind:?} {} {ground:?} slope {slope}",
                    if swept { "swept" } else { "unswept" }
                );
                failures.add("rest", name.clone(), "creep", creep);
                failures.add("rest", name.clone(), "increment", increment);
                failures.add("rest", name, "accel", accel);
            }
        }
    }
    compared
}

/// A body swinging at `speed` on a rigid joint of length 1.5 about a static
/// pivot, from +X toward +Y, into a wall across its circle at +Y.
fn judge_swings(skip_sweep: bool, frozen: bool, failures: &mut Failures) -> usize {
    let mut compared = 0;
    for speed in [15f32, 40., 120., 240.] {
        for kind in KINDS {
            compared += 1;
            let mut sim = scene();
            let body = sim.edit(|w| {
                no_gravity(w);
                shapes(w);
                w.resource_mut::<PhysicsConfig>().quiet_ticks = 65535;
                body(w, -0.1, 1.5, MotionKind::STATIC, block(0.1, 3.));
                let e = place(
                    w,
                    kind,
                    Vec3::new(1.5, 0., 0.),
                    Quat::IDENTITY,
                    !skip_sweep,
                    0.,
                    (Vec3::new(0., speed, 0.), 0.),
                );
                let pivot = body(w, 0., 0., MotionKind::STATIC, circle(0.05));
                let j = w.spawn(());
                set(
                    w,
                    j,
                    Joint2D {
                        endpoints: [pivot, e].map(EntityKey::from_entity),
                        rest_length: 1.5,
                        hertz: 0.,
                        damping_ratio: 1.,
                        ..Default::default()
                    },
                );
                e
            });
            let mut w = Run { sim, body, kind };
            let (mut deep, mut crossed) = ((0., 0), (0., 0));
            let mut closest = f64::INFINITY;
            let start = w.pose();
            let mut previous = D2::of(start.translation);
            if frozen {
                w.sim
                    .edit(|world| set_motion(world, body, Motion::Kinematic).unwrap());
            }
            for tick in 0..30 {
                w.step(tick, Seed::None);
                let pose = w.pose();
                // The wall's face toward the body is the line x = 0.
                let sep = separation(kind, pose, D2(1., 0.));
                let p = D2::of(pose.translation);
                if p.1 > -1.5 && p.1 < 4.5 {
                    closest = closest.min(sep);
                    see(&mut deep, -sep / (SLOP + 0.01), tick);
                }
                // Clip the full chord to the wall's open rectangle.
                if chord::crosses_box(
                    [previous.0 + 0.1, previous.1 - 1.5],
                    [p.0 - previous.0, p.1 - previous.1],
                    [0.1, 3.],
                ) {
                    see(&mut crossed, 2., tick);
                }
                previous = p;
            }
            let name = format!("{kind:?} swept swing speed {speed}");
            failures.add("reach", name.clone(), "missed", (closest / 0.03, 30));
            failures.add("reach", name.clone(), "sink", deep);
            failures.add("reach", name, "crossed", crossed);
        }
    }
    compared
}

/// A capsule laid level on a slope, its upper end touching, moving down it.
fn judge_landings(
    swept: bool,
    sink: f32,
    frozen: bool,
    launch: bool,
    failures: &mut Failures,
) -> usize {
    let mut compared = 0;
    for slope in [0.1f32, 0.2, 0.3] {
        for speed in [0.5f32, 2., 6., 15.] {
            for ground_kind in [Ground::Box, Ground::Polygon] {
                compared += 1;
                let mut sim = scene();
                let s = f64::from(slope);
                let (n, rise) = plane(s);
                let body = sim.edit(|w| {
                    w.insert_resource(Gravity2D {
                        acceleration: [0., -G as f32],
                    });
                    shapes(w);
                    ground(w, ground_kind, slope, MU as f32);
                    let centre = Vec3::new(-0.4, (0.2 / n.1) as f32, 0.);
                    let v = rise.scale(-f64::from(speed));
                    place(
                        w,
                        Kind::Capsule,
                        centre,
                        turn(std::f32::consts::FRAC_PI_2),
                        swept,
                        MU as f32,
                        (Vec3::new(v.0 as f32, v.1 as f32, 0.), 0.),
                    )
                });
                let mut w = Run {
                    sim,
                    body,
                    kind: Kind::Capsule,
                };
                let mut deep = (0., 0);
                let mut lift = (0., 0);
                let mut closest = f64::INFINITY;
                let start = w.pose();
                let gap = |pose| {
                    let (ends, r) = core(Kind::Capsule, pose);
                    ends.iter()
                        .map(|p| p.dot(n) - r)
                        .fold(f64::NEG_INFINITY, f64::max)
                };
                if frozen {
                    w.sim
                        .edit(|world| set_motion(world, body, Motion::Kinematic).unwrap());
                }
                for tick in 0..60 {
                    let seed = if launch {
                        Seed::Lift
                    } else if sink != 0. {
                        Seed::Sink
                    } else {
                        Seed::None
                    };
                    w.step(tick, seed);
                    closest = closest.min(gap(w.pose()));
                    see(&mut lift, (gap(w.pose()) - gap(start)) / 0.01, tick);
                    see(
                        &mut deep,
                        -separation(w.kind, w.pose(), n) / (SLOP + 0.003),
                        tick,
                    );
                }
                let name = format!(
                    "Capsule {} {ground_kind:?} slope {slope} speed {speed}",
                    if swept { "swept" } else { "unswept" }
                );
                failures.add("landing", name.clone(), "missed", (closest / 0.008, 60));
                failures.add("landing", name.clone(), "lift", lift);
                failures.add("landing", name, "deep", deep);
            }
        }
    }
    compared
}

fn check(name: &str, failures: Failures, compared: usize) {
    let report = failures.report(compared);
    println!("{name}: {report}");
    assert!(failures.0.is_empty(), "{name}: {report}");
}

#[test]
#[ignore = "hourly: the planar swept rest families"]
fn planar_unswept_controls_pass_every_judge() {
    let mut f = Failures::default();
    let n = all_slides(false, &mut f) + judge_rests(false, None, Seed::None, &mut f);
    assert_eq!(n, 552);
    check("controls", f, n);
}

#[test]
#[ignore = "hourly: the planar swept rest families"]
fn planar_swept_bodies_slide_rest_and_stop() {
    let mut f = Failures::default();
    let n = all_slides(true, &mut f);
    check("slide", f, n);
}

#[test]
#[ignore = "hourly: the planar swept rest families"]
fn planar_swept_bodies_rest_with_friction_tick_by_tick() {
    let mut f = Failures::default();
    let n = judge_rests(true, None, Seed::None, &mut f);
    assert_eq!(n, 40);
    check("rest", f, n);
}

#[test]
#[ignore = "hourly: the planar swept rest families"]
fn planar_swinging_bodies_meet_a_wall_their_bounds_missed() {
    let mut f = Failures::default();
    let n = judge_swings(false, false, &mut f);
    assert_eq!(n, 16);
    check("reach", f, n);
}

#[test]
#[ignore = "hourly: the planar swept rest families"]
fn planar_pivoting_capsules_land_within_the_slop() {
    let mut f = Failures::default();
    let n = judge_landings(false, 0., false, false, &mut f)
        + judge_landings(true, 0., false, false, &mut f);
    assert_eq!(n, 48);
    check("landing", f, n);
}

/// Holding the box costs travel, dropping friction at tick 58 changes its
/// speed increment, and lowering the capsule buries its end.
#[test]
fn the_planar_judges_refuse_a_held_a_slipping_and_a_deep_body() {
    let slide = Slide {
        kind: Kind::Box,
        ground: Ground::Box,
        slope: 0.,
        speed: 6.,
        back: false,
        spin: 0.,
        friction: false,
        swept: false,
    };
    for (seed, reason) in [
        (Seed::Lift, "lift"),
        (Seed::Sink, "sink"),
        (Seed::Spin, "spin"),
    ] {
        let mut f = Failures::default();
        judge_slides(&[slide], seed, &mut f);
        assert!(f.causes().contains(&reason), "{}", f.report(1));
    }
    for (slope, reason) in [(0.25, "creep"), (0.7, "accel")] {
        let mut f = Failures::default();
        judge_rests(false, Some((Kind::Box, slope)), Seed::Frictionless, &mut f);
        assert!(f.causes().contains(&reason), "{}", f.report(1));
    }
    let mut f = Failures::default();
    judge_slides(&[slide], Seed::None, &mut f);
    assert!(f.0.is_empty(), "{}", f.report(1));
    judge_slides(&[slide], Seed::Hold, &mut f);
    assert!(f.causes().contains(&"lag"), "{}", f.report(1));
    let mut f = Failures::default();
    judge_rests(false, Some((Kind::Box, 0.7)), Seed::None, &mut f);
    assert!(f.0.is_empty(), "{}", f.report(1));
    judge_rests(false, Some((Kind::Box, 0.7)), Seed::Slip, &mut f);
    let reasons: Vec<_> = f.0.iter().map(|r| (r.2, r.4)).collect();
    assert_eq!(reasons, [("increment", 58)], "{}", f.report(1));
    println!("missing friction: {}", f.report(1));
    let mut f = Failures::default();
    judge_landings(false, 0.01, false, false, &mut f);
    assert!(f.causes().contains(&"deep"), "{}", f.report(1));
}

#[path = "swept_rest/cases.rs"]
mod cases;

#[test]
fn missed_and_crossed_joint_swings_are_refused() {
    for (skip, held, cause) in [(true, false, "crossed"), (false, true, "missed")] {
        let mut failures = Failures::default();
        judge_swings(skip, held, &mut failures);
        assert!(failures.causes().contains(&cause), "{}", failures.report(1));
        if skip {
            assert!(
                failures.causes().contains(&"sink"),
                "{}",
                failures.report(1)
            );
        }
    }
}

#[test]
fn a_frozen_or_launched_capsule_fails_the_landing_judge() {
    for (held, up, cause) in [(true, false, "missed"), (false, true, "lift")] {
        let mut failures = Failures::default();
        judge_landings(true, 0., held, up, &mut failures);
        assert!(failures.causes().contains(&cause), "{}", failures.report(1));
    }
}

#[test]
#[ignore = "hourly: rolling and polygon friction"]
fn closed_forms_for_fast_rolling_and_polygon_friction() {
    for swept in [false, true] {
        let mut failures = Failures::default();
        for (kind, speed, slope) in [
            (Kind::Circle, 120., 0.),
            (Kind::Circle, 120., 0.7),
            (Kind::Circle, 0., 0.7),
            (Kind::Polygon, 15., 0.15),
        ] {
            let run = Slide {
                kind,
                speed,
                slope,
                ground: Ground::Box,
                friction: true,
                swept,
                back: true,
                spin: 0.,
            };
            let mut world = run.run();
            let (normal, rise) = plane(f64::from(slope));
            let direction = rise.scale(-1.);
            let acceleration = if kind == Kind::Circle {
                (2. / 3.) * G * f64::from(slope).sin()
            } else {
                G * (f64::from(slope).sin() - MU * f64::from(slope).cos())
            };
            let mut speed_error = (0., 0);
            let mut lift = (0., 0);
            for tick in 0..60 {
                world.step(tick, Seed::None);
                let target = f64::from(speed) + acceleration * (tick + 1) as f64 / 60.;
                let actual = world.velocity().0.dot(direction);
                see(&mut speed_error, (actual - target).abs() / 0.05, tick);
                see(
                    &mut lift,
                    separation(kind, world.pose(), normal) / 0.01,
                    tick,
                );
                if tick == 0 || tick == 59 {
                    println!(
                        "{} tick {} speed {actual:.7} expected {target:.7} normal velocity {:.7} support gap {:.7}",
                        run.name(),
                        tick + 1, world.velocity().0.dot(normal),
                        separation(kind, world.pose(), normal)
                    );
                }
            }
            failures.add("friction", run.name(), "speed", speed_error);
            failures.add("friction", run.name(), "lift", lift);
            judge_slides(&[run], Seed::None, &mut failures);
        }
        check("rolling and polygon friction", failures, 4);
    }
}
