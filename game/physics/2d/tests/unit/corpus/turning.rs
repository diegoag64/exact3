//! Generated turning pairs: touching and near-touching pairs of every
//! non-round shape kind (a box, a thin box, a capsule, a sealed pentagon and a
//! circle turning about a distant centre), with spins from a twentieth of a
//! turn to four turns a substep, lever arms from none to long, in both senses.
//! The time the sweep certifies is sampled densely against the authored
//! geometry: no sample may overlap. A pair whose motion first separates it
//! must be certified some turn.
use super::witness::{solid_separation, Part};
use super::*;

const SAMPLES: usize = 16_384;
/// Overlap tolerated at a sample beyond the starting gap.
const TOLERANCE: f32 = 1e-4;

#[derive(Clone, Copy, Debug)]
enum Shaped {
    Box,
    Thin,
    Capsule,
    Pentagon,
    Circle,
}
const SHAPED: [Shaped; 5] = [
    Shaped::Box,
    Shaped::Thin,
    Shaped::Capsule,
    Shaped::Pentagon,
    Shaped::Circle,
];

fn pentagon() -> Vec<Vec2> {
    (0..5)
        .map(|i| {
            let a = i as f32 * std::f32::consts::TAU / 5.;
            Vec2::new(0.3 * a.cos(), 0.3 * a.sin())
        })
        .collect()
}

impl Shaped {
    fn shape(self) -> Shape {
        match self {
            Shaped::Box => block(0.4, 0.15),
            Shaped::Thin => block(0.5, 0.02),
            Shaped::Capsule => Shape::Capsule {
                radius: 0.1,
                half_height: 0.3,
            },
            Shaped::Pentagon => block(0.3, 0.3),
            Shaped::Circle => circle(0.125),
        }
    }
    fn part(self) -> Part {
        let corners = |x: f32, y: f32| {
            [(-x, -y), (x, -y), (x, y), (-x, y)]
                .map(|(x, y)| Vec3::new(x, y, 0.))
                .to_vec()
        };
        match self {
            Shaped::Box => Part::planar(corners(0.4, 0.15)),
            Shaped::Thin => Part::planar(corners(0.5, 0.02)),
            Shaped::Capsule => Part::rounded(vec![Vec3::Y * -0.3, Vec3::Y * 0.3], 0.1),
            Shaped::Pentagon => {
                Part::planar(pentagon().iter().map(|v| Vec3::new(v.x, v.y, 0.)).collect())
            }
            Shaped::Circle => Part::rounded(vec![Vec3::ZERO], 0.125),
        }
    }
}

fn spawn(w: &mut World, s: Shaped, kind: u8, lever: Vec2, turn: f32) -> Entity {
    let e = body(w, 0., 0., kind, s.shape());
    if matches!(s, Shaped::Pentagon) {
        w.insert(
            e,
            ShapeRef {
                table_kind: 1,
                ordinal: 0,
            },
        );
    }
    let mut pose = w.require::<Transform>(e).0;
    pose.rotation = rotation_about_axis(Vec3::Z, turn);
    w.insert(e, Transform(pose));
    set(
        w,
        e,
        MassProps2D {
            local_centre: [lever.x, lever.y],
            inv_mass: 1.,
            inv_inertia: 2.,
        },
    );
    e
}

fn place(w: &mut World, e: Entity, at: Vec2) {
    let mut pose = w.require::<Transform>(e).0;
    pose.translation = Vec3::new(at.x, at.y, 0.);
    w.insert(e, Transform(pose));
}

/// One generated case.
#[derive(Clone, Copy, Debug)]
struct Case {
    turning: Shaped,
    other: Shaped,
    lever: f32,
    turns: f32,
    gap: f32,
    direction: f32,
    both: bool,
}

/// What a case shows: whether it was compared, an overlap found inside the
/// certified interval, and whether a separating pair was held at its start.
struct Outcome {
    compared: bool,
    overlap: Option<(f32, f32)>,
    separating: bool,
    certified: f32,
}

fn run(case: Case) -> Outcome {
    let h = 1. / 240.;
    let mut sim = scene();
    let refused = Outcome {
        compared: false,
        overlap: None,
        separating: false,
        certified: 0.,
    };
    sim.edit(|w| {
        no_gravity(w);
        w.insert_resource(Shapes2D::seal(vec![pentagon()], vec![]).unwrap());
        let lever = Vec2::new(-case.lever, 0.25 * case.lever);
        let a = spawn(w, case.turning, MotionKind::DYNAMIC, lever, 0.3);
        // Every third case turns the other body about a distant centre too.
        let other = if (case.direction as u32).is_multiple_of(3) {
            lever
        } else {
            Vec2::ZERO
        };
        let b = spawn(w, case.other, MotionKind::DYNAMIC, other, 1.1);
        let pose = |e: Entity, w: &World| w.require::<Transform>(e).0;
        let parts = |e: Entity, s: Shaped, w: &World| vec![s.part().placed(pose(e, w))];
        // Bring the other body in along `direction` to the stated gap.
        let u = Vec2::new(case.direction.cos(), case.direction.sin());
        let (mut near, mut far) = (0f32, 6f32);
        for _ in 0..60 {
            let mid = 0.5 * (near + far);
            place(w, b, u * mid);
            let gap =
                solid_separation(&parts(a, case.turning, w), &parts(b, case.other, w), true).0;
            if gap < case.gap {
                near = mid;
            } else {
                far = mid;
            }
        }
        place(w, b, u * far);
        let start = [pose(a, w), pose(b, w)];
        let gap0 = solid_separation(&parts(a, case.turning, w), &parts(b, case.other, w), true).0;
        let key = w.capability::<Physics2D>().key;
        let mut d = Derived::default();
        if d.refresh(w, &key, &mut Vec::new(), false).is_err() {
            return refused;
        }
        let (Some(pa), Some(pb)) = (d.get(a.index), d.get(b.index)) else {
            return refused;
        };
        let omega = case.turns * std::f32::consts::TAU / h;
        let mut bodies = [pa.body, pb.body];
        bodies[0].spin = omega;
        if case.both {
            bodies[1].spin = -0.5 * omega;
        }
        let (certified, impact) = match crate::ccd::certify(&d, bodies, (a, b), h, false) {
            Ok(t) => t.unwrap_or((h, false)),
            Err(_) => return refused,
        };
        let at = |s: f32| {
            let mut poses = start;
            for (i, body) in bodies.iter().enumerate() {
                let mut moved = *body;
                moved.drift(s).unwrap();
                poses[i].rotation = moved.pose.rotation;
                poses[i].translation = moved.pose.translation;
            }
            solid_separation(
                &[case.turning.part().placed(poses[0])],
                &[case.other.part().placed(poses[1])],
                true,
            )
            .0
        };
        let floor = gap0.min(0.) - TOLERANCE;
        let overlap = (0..=SAMPLES)
            .map(|k| certified * k as f32 / SAMPLES as f32)
            .map(|s| (s, at(s)))
            .find(|&(_, g)| g < floor);
        // Separating: the gap never falls below its start over the first
        // sixteenth of the substep and has opened by a thousandth by then.
        let separating = !impact
            && (1..=64).all(|k| at(h * k as f32 / 1024.) >= gap0)
            && at(h / 16.) >= gap0 + 1e-3;
        Outcome {
            compared: true,
            overlap,
            separating,
            certified,
        }
    })
}

fn cases() -> Vec<Case> {
    let mut all = Vec::new();
    let mut k = 0u32;
    for turning in SHAPED {
        for other in SHAPED {
            for lever in [0., 0.3, 1., 2.] {
                for turns in [0.05, 0.3, 1., 1. + 0.1 / std::f32::consts::TAU, 2.5, 4.] {
                    for sense in [1., -1.] {
                        for gap in [0., 0.01] {
                            k += 1;
                            all.push(Case {
                                turning,
                                other,
                                lever,
                                turns: turns * sense,
                                gap,
                                direction: (k % 7) as f32 * 0.9 + (k % 3) as f32,
                                both: k.is_multiple_of(5),
                            });
                        }
                    }
                }
            }
        }
    }
    all
}

/// Every overlap inside a certified interval and every separating pair held
/// at its start, with how many cases were compared.
fn failures(cases: &[Case]) -> (usize, usize, Vec<String>) {
    let mut found = Vec::new();
    let (mut compared, mut separating) = (0, 0);
    for &case in cases {
        let o = run(case);
        if !o.compared {
            continue;
        }
        compared += 1;
        if let Some((s, g)) = o.overlap {
            found.push(format!(
                "{case:?}: overlap {g} at {s} inside certified {}",
                o.certified
            ));
        }
        if o.separating {
            separating += 1;
            if o.certified == 0. {
                found.push(format!("{case:?}: separating pair certified no turn"));
            }
        }
    }
    (compared, separating, found)
}

#[test]
#[ignore = "the generated turning check runs hourly"]
fn no_certified_time_overlaps_and_separating_pairs_turn() {
    let cases = cases();
    let (compared, separating, found) = failures(&cases);
    for f in &found {
        println!("{f}");
    }
    println!(
        "{} cases, {compared} compared, {separating} separating, {} fail",
        cases.len(),
        found.len()
    );
    assert!(
        compared * 10 >= cases.len() * 9,
        "only {compared} cases were compared"
    );
    assert!(separating >= 600, "only {separating} separating cases");
    assert!(found.is_empty(), "{} cases fail", found.len());
}

/// The reading's case: two circles of radius one eighth on coincident pivots,
/// offset (1, 0) and (1, -1/4), the first turning 2π + 0.1 in one substep.
#[test]
#[ignore = "the generated turning check runs hourly"]
fn a_full_turn_does_not_pass_through_a_stationary_core() {
    let case = Case {
        turning: Shaped::Circle,
        other: Shaped::Circle,
        lever: 0.,
        turns: 1. + 0.1 / std::f32::consts::TAU,
        gap: 0.,
        direction: 0.,
        both: false,
    };
    let o = full_turn(case, false);
    assert!(o.compared);
    assert!(
        o.overlap.is_none(),
        "overlap {:?} inside {}",
        o.overlap,
        o.certified
    );
}

/// Seed: a stationary core given no reach certifies the pass-through.
#[test]
#[ignore = "negative control for the hourly turning check"]
fn seeded_stationary_core_without_reach_passes_through() {
    let case = Case {
        turning: Shaped::Circle,
        other: Shaped::Circle,
        lever: 0.,
        turns: 1. + 0.1 / std::f32::consts::TAU,
        gap: 0.,
        direction: 0.,
        both: false,
    };
    let o = full_turn(case, true);
    assert!(o.overlap.is_some(), "the seeded sweep certified no overlap");
}

fn full_turn(case: Case, seed: bool) -> Outcome {
    let h = 1. / 240.;
    let mut sim = scene();
    sim.edit(|w| {
        no_gravity(w);
        let a = spawn(
            w,
            Shaped::Circle,
            MotionKind::DYNAMIC,
            Vec2::new(-1., 0.),
            0.,
        );
        let b = spawn(
            w,
            Shaped::Circle,
            MotionKind::DYNAMIC,
            Vec2::new(-1., 0.25),
            0.,
        );
        place(w, b, Vec2::new(0., -0.25));
        let key = w.capability::<Physics2D>().key;
        let mut d = Derived::default();
        d.refresh(w, &key, &mut Vec::new(), false).unwrap();
        let mut bodies = [d.get(a.index).unwrap().body, d.get(b.index).unwrap().body];
        bodies[0].spin = case.turns * std::f32::consts::TAU / h;
        let certified = crate::ccd::certify(&d, bodies, (a, b), h, seed);
        let certified = certified.unwrap().map_or(h, |c| c.0);
        let start = bodies.map(|b| b.pose);
        let overlap = (0..=SAMPLES)
            .map(|k| certified * k as f32 / SAMPLES as f32)
            .map(|s| {
                let mut moved = bodies[0];
                moved.drift(s).unwrap();
                let pa = Part::rounded(vec![Vec3::ZERO], 0.125).placed(moved.pose);
                let pb = Part::rounded(vec![Vec3::ZERO], 0.125).placed(start[1]);
                (s, solid_separation(&[pa], &[pb], true).0)
            })
            .find(|&(_, g)| g < -TOLERANCE);
        Outcome {
            compared: true,
            overlap,
            separating: false,
            certified,
        }
    })
}
