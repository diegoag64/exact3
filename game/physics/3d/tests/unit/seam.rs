//! A capsule resting along a floor across its seam with a nearly coplanar,
//! upward-folded triangle: the seam's edge cannot support the floor normal,
//! so no point of the patch may stand on it, in either delivery order.
use super::*;

/// The scene's placement: a turn about Y and a shift, so the seam lies at
/// coordinates a binary32 clip rounds either side of.
fn placed(v: V) -> V {
    Quat::from_axis_angle(V::Y, 0.37).rotate(v) + V::new(0.13, 0., 0.29)
}

fn floor() -> TriMesh3D {
    let v = [
        V::new(-1., 0., -1.),
        V::new(-1., 0., 1.),
        V::new(1., 0., -1.),
        V::new(1., 0., 1.),
        // Folded up: one hundredth of a unit over half a unit.
        V::new(1.5, 0.005, 0.),
    ];
    TriMesh3D::seal(v.map(placed).into(), vec![[0, 1, 2], [1, 3, 2], [2, 3, 4]]).unwrap()
}

/// Every point of the patch whose mesh feature its triangle does not admit,
/// for a capsule crossing the seam at `turn` about Y through `z`.
fn unadmitted(flip: bool, turn: f32, z: f32, seed: bool) -> (usize, Vec<String>) {
    let m = floor();
    let mesh = Geometry {
        kind: Kind::Mesh(Shared::new(m.clone())),
        centre: V::ZERO,
        axes: [V::X, V::Y, V::Z],
    };
    let capsule = Geometry {
        kind: Kind::Round {
            radius: 0.1,
            half: 0.4,
        },
        centre: placed(V::new(0.8, 0.09, z)),
        axes: [V::new(0., -1., 0.), V::X, V::Z]
            .map(|v| Quat::from_axis_angle(V::Y, turn + 0.37).rotate(v)),
    };
    let mut s = GeoScratch {
        span_admission_seed: seed,
        ..Default::default()
    };
    let (a, b) = (mesh.part(0), capsule.part(0));
    let p = match flip {
        false => contact(&a, &b, V::ZERO, 0.005, &mut s),
        true => contact(&b, &a, V::ZERO, 0.005, &mut s).flip(),
    };
    let mut found = Vec::new();
    for pt in &p.points[..p.count] {
        let (i, feature) = ((pt.feature[0] / 7) as usize, (pt.feature[0] % 7) as usize);
        if !mesh::admits(&m, i, feature, pt.a, V::Y) {
            found.push(format!(
                "point {:?} on triangle {i} feature {feature}",
                pt.a
            ));
        }
    }
    (p.count, found)
}

fn seam_failures(seed: bool) -> Vec<String> {
    let mut found = Vec::new();
    for flip in [false, true] {
        for k in 0..400 {
            let (turn, z) = (0.0007 * k as f32 + 0.01, 0.05 + 0.00191 * k as f32);
            let (count, bad) = unadmitted(flip, turn, z, seed);
            assert!(count >= 1, "delivered flipped {flip}: no contact");
            found.extend(
                bad.into_iter()
                    .map(|b| format!("flipped {flip} turn {turn}: {b}")),
            );
        }
    }
    found
}

#[test]
fn a_span_end_on_a_folded_seam_is_not_kept() {
    let found = seam_failures(false);
    assert!(found.is_empty(), "{found:#?}");
}

/// Seed: span ends kept without admission stand on the seam's edge.
#[test]
fn seeded_unadmitted_span_end_is_refused() {
    assert!(
        !seam_failures(true).is_empty(),
        "no span end stood on the seam"
    );
}
