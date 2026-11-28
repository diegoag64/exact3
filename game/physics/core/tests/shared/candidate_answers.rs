//! Binary64 definitions for the additional spatial shapes. No input is read
//! from a tier's table or derived geometry.
use super::*;

/// The inscribed prism from its definition. The circular support function
/// below checks its radial error independently, including between vertices.
pub(super) fn prism_at(pose: Pose) -> Vec<Piece> {
    let points = [-0.5, 0.5]
        .into_iter()
        .flat_map(|y| {
            (0..24).map(move |i| {
                let t = f64::from(i) * std::f64::consts::TAU / 24.;
                place_wide(pose, [0.5 * t.cos(), y, 0.5 * t.sin()])
            })
        })
        .collect();
    vec![Piece::hull(points, 0.)]
}

#[test]
#[ignore = "the cylinder approximation follows the independent query reference"]
fn inscribed_cylinder_deficit_is_bounded_and_attained_between_vertices() {
    if PLANAR_QUERY {
        return;
    }
    let prism = prism_at(Pose::IDENTITY);
    let round = cylinder([0., 1., 0.], 0.5, 0.5);
    let mut largest: f64 = 0.;
    for i in 0..(24 * 128) {
        let t = f64::from(i) * std::f64::consts::TAU / (24. * 128.);
        let axis = [t.cos(), 0., t.sin()];
        let inside = dot(axis, prism[0].support(axis));
        let outside = dot(axis, round[0].support(axis));
        assert!(inside <= outside + 1e-12);
        largest = largest.max(outside - inside);
    }
    let limit = 0.5 * (1. - (std::f64::consts::PI / 24.).cos());
    println!("cylinder maximum radial deficit: {largest:.12} of {limit:.12}");
    assert!((largest - limit).abs() < 1e-12);
}

fn cylinder(axis: P, radius: f64, half_height: f64) -> Vec<Piece> {
    vec![Piece {
        points: vec![[0.; 3]],
        radius: 0.,
        cylinder: Some(Cylinder {
            axis: scale(axis, 1. / norm(axis)),
            half_height,
            radius,
        }),
    }]
}

pub(super) fn point_hull_at(pose: Pose) -> Vec<Piece> {
    let points = [
        [0.5, 0.5, 0.5],
        [-0.5, -0.5, 0.5],
        [0.5, -0.5, -0.5],
        [-0.5, 0.5, -0.5],
        [0.; 3],
    ]
    .map(|p| place_wide(pose, p));
    point_hull(&points)
}

fn point_hull(points: &[P]) -> Vec<Piece> {
    // A linear functional reaches its maximum on an input point. It needs
    // no facets, winding or choice of hull builder.
    vec![Piece::hull(points.to_vec(), 0.)]
}

#[derive(Clone, Copy, PartialEq)]
enum Seed {
    Clean,
    WideCylinder,
    HullVertexLost,
}

fn readings(seed: Seed) -> Vec<(&'static str, f64, f64)> {
    if PLANAR_QUERY {
        return Vec::new();
    }
    let circle = cylinder(
        [0., 1., 0.],
        if seed == Seed::WideCylinder { 1.5 } else { 1. },
        2.,
    );
    let mut points = vec![
        [1., 1., 1.],
        [-1., -1., 1.],
        [1., -1., -1.],
        [-1., 1., -1.],
        [0., 0., 0.],
        [1., 1., 1.],
    ];
    if seed == Seed::HullVertexLost {
        points.retain(|p| *p != [1.; 3]);
    }
    let hull = point_hull(&points);
    let dist = |p, shape: &[Piece]| {
        let point = Piece::hull(vec![p], 0.);
        shape
            .iter()
            .map(|b| gap(&point, b).0)
            .fold(f64::INFINITY, f64::min)
    };
    let ray = |p, shape: &[Piece]| {
        let point = Piece::hull(vec![p], 0.);
        shape
            .iter()
            .filter_map(|b| match first_contact(&point, b, [0., -4., 0.], 1e-10) {
                Contact::At(t, _) => Some(t * 4.),
                _ => None,
            })
            .fold(f64::INFINITY, f64::min)
    };
    vec![
        ("cylinder side", dist([2., 0., 0.], &circle), 1.),
        ("cylinder cap", ray([0., 3., 0.], &circle), 1.),
        ("cylinder rim", dist([2., 3., 0.], &circle), 2f64.sqrt()),
        ("point hull extreme", dist([2., 2., 2.], &hull), 3f64.sqrt()),
        ("point hull interior", dist([0.; 3], &hull), 0.),
    ]
}

fn wrong(samples: &[(&'static str, f64, f64)]) -> Vec<&'static str> {
    samples
        .iter()
        .filter(|&&(_, read, want)| read != want && (read - want).abs() > 1e-8)
        .map(|&(name, _, _)| name)
        .collect()
}

#[test]
#[ignore = "the spatial shape reference runs with the hourly query instruments"]
fn definitions_and_seeded_changes() {
    if PLANAR_QUERY {
        return;
    }
    let clean = readings(Seed::Clean);
    println!("{clean:?}");
    assert_eq!(clean.len(), 5);
    assert!(wrong(&clean).is_empty(), "{:?}", wrong(&clean));
    for (seed, expected) in [
        (Seed::WideCylinder, &["cylinder side", "cylinder rim"][..]),
        (Seed::HullVertexLost, &["point hull extreme"]),
    ] {
        let failures = wrong(&readings(seed));
        println!("seed refused by {failures:?}");
        assert_eq!(failures, expected);
    }
}
