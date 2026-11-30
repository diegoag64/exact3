//! Mass-weighted projection onto the intersection of the measured contact half-spaces.
use super::*;

const DIM: usize = 24;
type Row = [f64; DIM];
fn dot(a: Row, b: Row) -> f64 {
    a.into_iter().zip(b).map(|(x, y)| x * y).sum()
}

// Enumerate binding subsets. A one-plane Gram system is a scalar division;
// two planes use their 2x2 determinant. Pivot the larger systems.
pub(super) fn solve(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Option<Vec<f64>> {
    if b.len() == 1 {
        return (a[0][0] > 0.).then(|| vec![b[0] / a[0][0]]);
    }
    if b.len() == 2 {
        let det = a[0][0] * a[1][1] - a[1][0] * a[0][1];
        return (det > 1e-14).then(|| {
            vec![
                (b[0] * a[1][1] - b[1] * a[0][1]) / det,
                (b[1] * a[0][0] - b[0] * a[1][0]) / det,
            ]
        });
    }
    for i in 0..b.len() {
        let p = (i..b.len()).max_by(|&x, &y| a[x][i].abs().total_cmp(&a[y][i].abs()))?;
        if a[p][i].abs() < 1e-14 {
            return None;
        }
        a.swap(i, p);
        b.swap(i, p);
        let diag = a[i][i];
        for x in &mut a[i] {
            *x /= diag;
        }
        b[i] /= diag;
        for j in 0..b.len() {
            if i == j {
                continue;
            }
            let k = a[j][i];
            for c in i..b.len() {
                a[j][c] -= k * a[i][c];
            }
            b[j] -= k * b[i];
        }
    }
    Some(b)
}
fn oracle(v: Row, inv: Row, planes: &[(Row, f64)]) -> Row {
    for mask in 0..1usize << planes.len() {
        let active: Vec<_> = planes
            .iter()
            .enumerate()
            .filter(|(j, _)| mask & (1 << j) != 0)
            .map(|(_, r)| r)
            .collect();
        let columns: Vec<Row> = active
            .iter()
            .map(|(n, _)| std::array::from_fn(|k| inv[k] * n[k]))
            .collect();
        let gram = active
            .iter()
            .map(|(n, _)| columns.iter().map(|c| dot(*c, *n)).collect())
            .collect();
        let Some(lambda) = solve(gram, active.iter().map(|(n, b)| dot(v, *n) - b).collect()) else {
            continue;
        };
        if lambda.iter().any(|&x| x < -1e-9) {
            continue;
        }
        let candidate = std::array::from_fn(|k| {
            v[k] - columns
                .iter()
                .zip(&lambda)
                .map(|(c, l)| c[k] * l)
                .sum::<f64>()
        });
        if planes.iter().all(|(n, b)| dot(candidate, *n) <= b + 1e-9) {
            return candidate;
        }
    }
    panic!("inconsistent contact planes {planes:?}");
}

pub(super) fn setup(w: &mut World) {
    no_gravity(w);
    w.resource_mut::<Limits>().max_ccd_advances = 0;
    let mut c = w.resource_mut::<PhysicsConfig>();
    c.substeps = 1;
    c.contact_hertz = 12.;
    drop(c);
    w.capability_mut::<Tier>().state.2.ccd.audit.law = Some(vec![]);
}

pub(super) fn samples(sim: &mut Sim) -> Vec<(crate::V, [crate::Body; 2], [crate::Body; 2])> {
    sim.edit(|w| {
        w.capability::<Tier>()
            .state
            .2
            .ccd
            .audit
            .law
            .as_ref()
            .unwrap()
            .iter()
            .map(|(n, ids, input, output)| (*n, ids.map(|i| input[i]), ids.map(|i| output[i])))
            .collect()
    })
}
pub(super) fn measure(sim: &mut Sim) -> (usize, f64, f64, f64) {
    let samples = sim.edit(|w| {
        w.capability::<Tier>()
            .state
            .2
            .ccd
            .audit
            .law
            .clone()
            .unwrap()
    });
    let mut planes: Vec<(Row, f64)> = vec![];
    let mut readings = (0, 0f64, 0f64, 0f64);
    for (normal, ids, input, output) in samples {
        assert!(input.len() * 3 <= DIM);
        let n = vector(normal);
        let inv: Row = std::array::from_fn(|k| {
            input
                .get(k / 3)
                .filter(|b| b.dynamic())
                .map_or(0., |b| f64::from(b.mass.inv_mass))
        });
        let v = std::array::from_fn(|k| input.get(k / 3).map_or(0., |b| vector(b.v)[k % 3]));
        let actual = std::array::from_fn(|k| output.get(k / 3).map_or(0., |b| vector(b.v)[k % 3]));
        let row = std::array::from_fn(|k| {
            if k / 3 == ids[0] {
                n[k % 3]
            } else if k / 3 == ids[1] {
                -n[k % 3]
            } else {
                0.
            }
        });
        if !planes.contains(&(row, 0.)) {
            planes.push((row, 0.));
        }
        for i in ids {
            if input[i].dynamic() {
                readings.3 = readings.3.max(
                    planes
                        .iter()
                        .filter(|(row, _)| row[i * 3..i * 3 + 3].iter().any(|&v| v != 0.))
                        .count() as f64,
                );
            }
        }
        let want = oracle(v, inv, &planes);
        let energy = |v: Row| {
            (0..DIM)
                .filter(|&k| inv[k] > 0.)
                .map(|k| 0.5 * v[k] * v[k] / inv[k])
                .sum::<f64>()
        };
        let tolerance = 3e-5 * (1. + energy(v) + energy(want));
        // Equality tests both the mass-weighted normal impulse and all unconstrained tangents.
        readings.0 += 1;
        readings.1 = readings.1.max((energy(actual) - energy(want)) / tolerance);
        readings.2 = readings.2.max(
            (0..DIM)
                .map(|k| (actual[k] - want[k]).abs())
                .fold(0., f64::max)
                / (3e-5 * (1. + dot(v, v).sqrt())),
        );
        // Zero is feasible for all static supports and for an isolated
        // dynamic pair. The mass projection then cannot increase energy.
        if planes.iter().all(|(_, speed)| *speed >= 0.)
            && input.iter().all(|b| b.dynamic() || b.v == crate::V::ZERO)
        {
            assert!(energy(actual) <= energy(v) + tolerance);
        }
    }
    readings
}

fn balls(cos: f32, partner: Option<f32>, third: bool) -> Sim {
    balls_at(cos, partner, third, 0., 0.)
}
fn balls_at(cos: f32, partner: Option<f32>, third: bool, gap: f32, shift: f32) -> Sim {
    balls_with_mass(cos, partner, third, gap, shift, 1.)
}
fn balls_with_mass(
    cos: f32,
    partner: Option<f32>,
    third: bool,
    gap: f32,
    shift: f32,
    inverse: f32,
) -> Sim {
    let mut sim = scene();
    sim.edit(|w| {
        setup(w);
        let sin = if cos == 0.9 {
            0.436
        } else {
            (1. - cos * cos).sqrt()
        };
        let k = body(w, 0., 0., 2, circle(0.125));
        let m = body(
            w,
            (0.25 + gap)
                * if partner.is_some_and(|p| p > 2.) {
                    -1.
                } else {
                    1.
                },
            0.,
            if partner.is_some() { 2 } else { 0 },
            circle(0.125),
        );
        let mut mass = *w.require::<Mass>(m);
        mass.inv_mass = inverse;
        set(w, m, mass);
        let b = body(w, shift + 0.136 * cos, -0.136 * sin, 0, circle(0.01));
        if third && !PLANAR {
            let mut p = w.require::<Transform>(b).0;
            p.translation.y *= -0.6;
            p.translation.z = 0.8 * 0.136 * sin;
            w.insert(b, Transform(p));
        }
        for e in [k, m, b] {
            w.insert(
                e,
                Material {
                    friction: 0.,
                    restitution: 0.,
                },
            );
        }
        if third {
            let c = body(w, 0.002, 0.138, 0, circle(0.01));
            w.insert(
                c,
                Material {
                    friction: 0.,
                    restitution: 0.,
                },
            );
        }
        select_sweep(w, k, true);
        select_sweep(w, m, true);
        motion(
            w,
            k,
            Vec3::new(
                2.,
                if third { 1. } else { 0. },
                if third && !PLANAR { 1. } else { 0. },
            ),
            Vec3::ZERO,
        );
        motion(w, m, Vec3::X * partner.unwrap_or(0.), Vec3::ZERO);
    });
    sim.step(1);
    sim
}
#[test]
fn clamp_law_three_balls() {
    let mut touching = balls(0.9, Some(1.), false);
    let first = measure(&mut touching);
    let mut kinetic = 0.;
    touching.world().query::<&Velocity>().for_each(|v| {
        kinetic += v
            .linear
            .into_iter()
            .map(|x| f64::from(x).powi(2))
            .sum::<f64>()
            / 2.;
    });
    println!(
        "three balls starting in contact: {} clamps, final energy {kinetic}",
        first.0
    );
    assert!(first.0 > 0 && first.1 <= 1. && first.2 <= 1.);
    let mut sim = balls_at(0.9, Some(1.), false, 0.006, 0.012);
    let r = measure(&mut sim);
    let total = sim.edit(|w| {
        let events = w
            .capability::<Tier>()
            .state
            .2
            .ccd
            .audit
            .law
            .as_ref()
            .unwrap();
        events
            .last()
            .unwrap()
            .3
            .iter()
            .filter(|b| b.dynamic())
            .map(|b| {
                vector(b.v).into_iter().map(|v| v * v).sum::<f64>()
                    / (2. * f64::from(b.mass.inv_mass))
            })
            .sum::<f64>()
    });
    println!(
        "three balls with flight gaps: {} clamps, final clamp energy {total}",
        r.0
    );
    assert!(
        r.3 >= 2. && r.1 <= 1. && r.2 <= 1.,
        "{r:?}, total kinetic energy {total}"
    );
}
#[test]
fn clamp_law_planes() {
    let mut max = [0f64; 3];
    for degree in 0..=180 {
        let cos = exact_game_math::cos((degree as f32).to_radians());
        for partner in [None, Some(0.), Some(1.)] {
            for third in [false, true] {
                let r = measure(&mut balls(cos, partner, third));
                max = [max[0].max(r.1), max[1].max(r.2), max[2].max(r.3)];
            }
        }
    }
    assert!(max[2] >= 2. && max[0] <= 1. && max[1] <= 1., "{max:?}");
}

/// A translating prescribed wall supplies its own normal rate. Tangential
/// translation of the wall transfers no momentum to the sliding sphere.
#[test]
fn clamp_law_prescribed_rates() {
    for slope in [-0.8f32, -0.3, 0., 0.6] {
        let q = exact_game_math::Quat::from_axis_angle(Vec3::Z, slope);
        let n = q.rotate(Vec3::Y);
        let tangent = q.rotate(Vec3::X);
        for rate in [-1., 0., 1.5] {
            let mut sim = scene();
            let ball = sim.edit(|w| {
                setup(w);
                let centre = n * (-0.25);
                let wall = body(w, centre.x, centre.y, 1, block(3., 0.25));
                let pose = Pose {
                    translation: centre,
                    rotation: q,
                    ..Pose::IDENTITY
                };
                w.insert(wall, Transform(pose));
                let target = Pose {
                    translation: centre + (n * rate + tangent * 2.) / 60.,
                    ..pose
                };
                w.insert(
                    wall,
                    KinematicTarget {
                        active: 1,
                        pose: target,
                    },
                );
                let start = n * 0.131;
                let ball = body(w, start.x, start.y, 2, circle(0.125));
                for e in [wall, ball] {
                    w.insert(
                        e,
                        Material {
                            friction: 0.,
                            restitution: 0.,
                        },
                    );
                }
                select_sweep(w, ball, true);
                motion(w, ball, n * (rate - 3.) + tangent * 0.4, Vec3::ZERO);
                ball
            });
            sim.step(1);
            let (count, energy, change, _) = measure(&mut sim);
            assert!(
                count > 0 && energy <= 1. && change <= 1.,
                "normal {n:?}, rate {rate}: energy {energy}, change {change}"
            );
            let want = n * rate + tangent * 0.4;
            let got = sim.world().require::<Velocity>(ball).linear;
            assert!(
                (got[0] - want.x).abs().max((got[1] - want.y).abs()) < 3e-5,
                "normal {n:?} rate {rate}: {got:?} expected {want:?}"
            );
        }
    }
}

#[test]
fn clamp_law_coupled_moving_partner() {
    let mut count = 0;
    for degree in [1, 3, 8, 15, 30] {
        for (speed, inverse) in [(3., 0.125), (4., 1.), (5., 4.)] {
            let cos = exact_game_math::cos((degree as f32).to_radians());
            let r = measure(&mut balls_with_mass(
                cos,
                Some(speed),
                false,
                0.006,
                0.02,
                inverse,
            ));
            assert!(
                r.1 <= 1. && r.2 <= 1.,
                "angle {degree} speed {speed}: {r:?}"
            );
            count += usize::from(r.3 >= 2.);
        }
    }
    assert!(count > 0);
}

/// The first wall removes the downward velocity. Scale its surviving tangent
/// so that it still reaches the second wall, even one degree from parallel.
#[test]
fn clamp_law_meets_both_walls_at_every_interior_degree() {
    use exact_game_math::Quat;
    for degree in 1..180 {
        let theta = (degree as f32).to_radians();
        let (sin, cos) = exact_game_math::sin_cos(theta);
        let normal = Vec3::new(sin, -cos, 0.);
        let rotation = Quat::from_axis_angle(Vec3::Z, theta - std::f32::consts::FRAC_PI_2);
        let mut sim = scene();
        sim.edit(|w| {
            setup(w);
            let ball = body(w, 0., 0.131, 2, circle(0.125));
            let floor = floor(w);
            let centre = normal * (normal.y * 0.131 + 0.125 + 0.05 + 0.03);
            let other = body(w, centre.x, centre.y, 0, block(0.05, 12.));
            w.insert(
                other,
                Transform(Pose {
                    translation: centre,
                    rotation,
                    ..Pose::IDENTITY
                }),
            );
            for e in [ball, floor, other] {
                w.insert(
                    e,
                    Material {
                        friction: 0.,
                        restitution: 0.,
                    },
                );
            }
            select_sweep(w, ball, true);
            motion(w, ball, Vec3::new(4. / sin, -6., 0.), Vec3::ZERO);
        });
        sim.step(1);
        let (count, energy, change, planes) = measure(&mut sim);
        assert!(
            count >= 2 && planes >= 2. && energy <= 1. && change <= 1.,
            "angle {degree}: {count} clamps, {planes} planes, energy {energy}, velocity {change}"
        );
    }
}
