//! Composition (check 1): a chain's world pose, a matrix where the product shears and
//! only there, the pose nearest a product that has no inverse, a rotation that
//! is not of length one, and a reparent that keeps the world pose or refuses.

use super::*;

/// Whether a pose sends each local axis, and the origin, where a reference matrix
/// does, within `tolerance`.
fn sends_axes(found: Pose, reference: M4, tolerance: f64) -> Result<(), f64> {
    let off = distance(matrix(found), reference);
    match off <= tolerance {
        true => Ok(()),
        false => Err(off),
    }
}

fn composition(seed: Option<Seed>) -> Check {
    let mut sim = empty(seed)?;
    let even = [
        pose([1.0, 2.0, 3.0], turn(Vec3::Z, 30.0), [2.0; 3]),
        pose([0.5, 0.0, -1.0], turn(Vec3::X, 45.0), [0.5; 3]),
        pose([0.0, 3.0, 0.0], turn(Vec3::Y, -60.0), [1.5; 3]),
        pose(
            [2.0, -1.0, 0.25],
            turn(Vec3::new(0.6, 0.8, 0.0), 20.0),
            [3.0; 3],
        ),
    ];
    let uneven = [
        pose([1.0, 0.0, 0.0], turn(Vec3::Y, 10.0), [2.0, 1.0, 0.5]),
        pose([0.0, 1.0, 0.0], turn(Vec3::Z, 45.0), [1.0; 3]),
        pose([0.5, 0.5, 0.0], Quat::IDENTITY, [1.0, 3.0, 1.0]),
    ];
    let (four, sheared) = sim.edit(|w| (chain(w, &even), chain(w, &uneven)));
    let world = sim.world();
    let mut reference = [[0.0; 4]; 4];
    (0..4).for_each(|i| reference[i][i] = 1.0);
    for (e, local) in four.iter().zip(even) {
        reference = product(reference, matrix(local));
        let got = world.require::<WorldPose>(*e).0;
        let off = distance(matrix(got), reference);
        ensure!(
            off < 1e-4,
            "the chain's world pose of {e} is {off} from the product"
        );
        ensure!(
            !world.has::<WorldMatrix>(*e),
            "{e}, under even scales, has a world matrix"
        );
    }
    ensure!(
        !world.has::<WorldMatrix>(sheared[0]),
        "a root scaled unevenly has a world matrix"
    );
    let mut reference = matrix(uneven[0]);
    for (e, local) in sheared.iter().zip(uneven).skip(1) {
        reference = product(reference, matrix(local));
        let found = world.get::<WorldMatrix>(*e).map(|m| rows(m.0));
        let found = found.ok_or(format!(
            "{e}, a rotated child under an uneven scale, has no world matrix"
        ))?;
        let off = distance(found, reference);
        ensure!(
            off < 1e-5,
            "the world matrix of {e} is {off} from the product"
        );
        let nearest = world.require::<WorldPose>(*e).0;
        let naive = uneven[0].compose(uneven[1]);
        ensure!(
            distance(matrix(nearest), reference) <= distance(matrix(naive), reference),
            "the world pose of {e} is further from its matrix than a plain composition"
        );
    }
    // Unrotated, the child no longer shears, and its matrix goes.
    sim.edit(|w| {
        w.insert(
            sheared[1],
            Transform(pose([0.0; 3], Quat::IDENTITY, [1.0; 3])),
        )
    });
    let world = sim.world();
    ensure!(
        sheared.iter().all(|e| !world.has::<WorldMatrix>(*e)),
        "a chain that no longer shears keeps a world matrix"
    );
    Ok(())
}

#[test]
fn a_world_pose_is_its_chain_composed_and_a_shear_is_a_matrix() {
    composition(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_shear_kept_as_a_pose_is_refused() {
    refused(
        composition(Some(Seed::Hier(HierFault::PoseForShear))),
        "has no world matrix",
    );
}

/// A parent and a child, posed, under an edit; the child's world pose and matrix.
fn pair(sim: &mut Sim, parent: Pose, child: Pose) -> (Pose, Option<M4>) {
    let e = sim.edit(|w| chain(w, &[parent, child])[1]);
    let w = sim.world();
    let found = w.require::<WorldPose>(e).0;
    (found, w.get::<WorldMatrix>(e).map(|m| rows(m.0)))
}

/// The tolerance of these checks: how far, as the distance between two 4 × 4
/// matrices, a world pose may be from the product of its chain in f64.
const NEAR: f64 = 1e-5;

/// Under an uneven scale, a child turned by a quarter or a half turn about an
/// axis does not shear: its product is a pose, and it has no matrix.
fn no_shear_no_matrix(seed: Option<Seed>) -> Check {
    let mut sim = empty(seed)?;
    let tilted = |s: [f32; 3]| pose([1.0, 2.0, 3.0], turn(Vec3::Y, 30.0), s);
    let local = |r: Quat| pose([0.5, -1.0, 0.25], r, [1.0, 0.5, 2.0]);
    let cases = [
        (
            "a half turn under (2, 1, 1)",
            [2.0, 1.0, 1.0],
            turn(Vec3::Z, 180.0),
        ),
        (
            "a half turn under (2, 2, 2)",
            [2.0; 3],
            turn(Vec3::Z, 180.0),
        ),
        (
            "a quarter turn under (2, 1, 1)",
            [2.0, 1.0, 1.0],
            turn(Vec3::Z, 90.0),
        ),
        (
            "a quarter turn about x under (1, 3, 0.5)",
            [1.0, 3.0, 0.5],
            turn(Vec3::X, -90.0),
        ),
    ];
    for (what, scale, rotation) in cases {
        let (parent, child) = (tilted(scale), local(rotation));
        let (found, m) = pair(&mut sim, parent, child);
        ensure!(
            m.is_none(),
            "{what} has a world matrix, though its product does not shear"
        );
        let reference = product(matrix(parent), matrix(child));
        let off = sends_axes(found, reference, NEAR);
        ensure!(
            off.is_ok(),
            "the world pose of {what} is {off:?} from its product"
        );
    }
    Ok(())
}

#[test]
fn a_product_that_does_not_shear_has_no_matrix_and_is_its_pose() {
    no_shear_no_matrix(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_shear_decided_by_structure_is_refused() {
    refused(
        no_shear_no_matrix(Some(Seed::Hier(HierFault::ShearByStructure))),
        "a half turn under (2, 1, 1) has a world matrix",
    );
}

/// A product with no inverse keeps the rotation it has: a zero scale is on the
/// dead axis, and every other axis goes where the matrix sends it.
fn singular_keeps_rotation(seed: Option<Seed>) -> Check {
    let mut sim = empty(seed)?;
    let half = Quat {
        x: 0.0,
        y: 0.0,
        z: 1.0,
        w: 0.0,
    };
    let cases = [
        ("a half turn under (0, 1, 1)", [0.0, 1.0, 1.0], half),
        (
            "a quarter turn under (2, 0, 1)",
            [2.0, 0.0, 1.0],
            turn(Vec3::Z, 90.0),
        ),
        (
            "a quarter turn about x under (1, 0, 0)",
            [1.0, 0.0, 0.0],
            turn(Vec3::X, 90.0),
        ),
    ];
    for (what, scale, rotation) in cases {
        let parent = pose([1.0, 0.0, -2.0], Quat::IDENTITY, scale);
        let child = pose([0.0, 1.0, 0.5], rotation, [1.0; 3]);
        let (found, m) = pair(&mut sim, parent, child);
        let reference = product(matrix(parent), matrix(child));
        let off = sends_axes(found, reference, NEAR);
        ensure!(
            off.is_ok(),
            "the world pose of {what} sends a local axis elsewhere than its matrix: {off:?} \
             from it, as {found:?}"
        );
        ensure!(
            m.is_none(),
            "{what} has a world matrix, though it does not shear"
        );
    }
    // Sheared and singular: no pose sends every axis where the matrix does, and
    // the one written is finite.
    let parent = pose([0.0; 3], Quat::IDENTITY, [2.0, 0.0, 1.0]);
    let child = pose([0.0; 3], turn(Vec3::Z, 45.0), [1.0; 3]);
    let (found, m) = pair(&mut sim, parent, child);
    let reference = product(matrix(parent), matrix(child));
    let m = m.ok_or("a turn of 45 degrees under (2, 0, 1) has no world matrix")?;
    ensure!(
        distance(m, reference) < NEAR,
        "its world matrix is not its product"
    );
    let finite = matrix(found).iter().flatten().all(|v| v.is_finite());
    ensure!(finite, "its world pose is not finite: {found:?}");
    Ok(())
}

#[test]
fn a_product_with_no_inverse_keeps_the_rotation_it_has() {
    singular_keeps_rotation(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_singular_product_posed_without_its_rotation_is_refused() {
    refused(
        singular_keeps_rotation(Some(Seed::Hier(HierFault::SingularIdentity))),
        "the world pose of a half turn under (0, 1, 1) sends a local axis elsewhere",
    );
}

/// A transform's rotation is brought to length one where the step admits it: a
/// multiple of a rotation is that rotation, and a rotation of no length is none.
fn rotation_admitted(seed: Option<Seed>) -> Check {
    let mut sim = empty(seed)?;
    let q = turn(Vec3::new(0.6, 0.0, 0.8), 70.0);
    let scaled = |k: f32| Quat {
        x: q.x * k,
        y: q.y * k,
        z: q.z * k,
        w: q.w * k,
    };
    let parent = pose([1.0, 0.0, 0.0], turn(Vec3::X, 20.0), [2.0; 3]);
    let at = |r: Quat| pose([0.0, 1.0, 0.0], r, [1.0; 3]);
    let (unit, _) = pair(&mut sim, parent, at(q));
    for k in [2.0, 0.5] {
        let (found, _) = pair(&mut sim, parent, at(scaled(k)));
        let off = distance(matrix(found), matrix(unit));
        ensure!(
            off < NEAR,
            "a rotation of length {k} is drawn {off} from the rotation it is a multiple of"
        );
    }
    let (found, _) = pair(&mut sim, parent, at(scaled(0.0)));
    let (none, _) = pair(&mut sim, parent, at(Quat::IDENTITY));
    ensure!(
        distance(matrix(found), matrix(none)) < NEAR,
        "a rotation of no length is drawn as {:?}, not as no turn",
        found.rotation
    );
    Ok(())
}

#[test]
fn a_rotation_not_of_length_one_is_brought_to_it_where_the_step_admits_it() {
    rotation_admitted(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_rotation_admitted_as_given_is_refused() {
    refused(
        rotation_admitted(Some(Seed::Hier(HierFault::RotationAsGiven))),
        "a rotation of length 2 is drawn",
    );
}

/// `set_parent_keep_world` under a parent whose world has no inverse refuses,
/// naming the parent and the fix, and changes nothing.
fn keep_world_refuses_singular(seed: Option<Seed>) -> Check {
    let mut sim = empty(seed)?;
    let at = |s: [f32; 3]| pose([1.0, -1.0, 2.0], turn(Vec3::X, 30.0), s);
    let (child, parents) = sim.edit(|w| {
        let child = chain(w, &[pose([0.5, 2.0, 0.0], turn(Vec3::Z, 40.0), [1.0; 3])])[0];
        let flat = chain(w, &[at([0.0, 1.0, 1.0])])[0];
        let zero = chain(w, &[at([0.0; 3])])[0];
        // Its inverse is finite in no f32: the result is checked before it is written.
        let tiny = chain(w, &[at([1e-39, 1.0, 1.0])])[0];
        let under = chain(w, &[at([1.0, 0.0, 1.0]), Pose::IDENTITY])[1];
        (child, [flat, zero, tiny, under])
    });
    let before = sim.hash();
    for parent in parents {
        let found = sim.edit(|w| w.set_parent_keep_world(child, Some(parent)));
        let Err(refusal) = found else {
            let local = sim.world().require::<Transform>(child).0;
            return Err(format!(
                "keeping its world under {parent} was not refused, and wrote {local:?}"
            ));
        };
        ensure!(
            refusal == ParentRefused::Singular { parent },
            "keeping its world under {parent} gave {refusal:?}"
        );
        let message = refusal.to_string();
        for part in [
            parent.to_string().as_str(),
            "non-zero scale",
            "`set_parent`",
        ] {
            ensure!(message.contains(part), "{message:?} does not say {part:?}");
        }
        let w = sim.world();
        ensure!(
            w.parent(child).is_none() && w.children(parent).next().is_none(),
            "a refusal under {parent} changed the links"
        );
        ensure!(
            sim.hash() == before,
            "a refusal under {parent} changed the world"
        );
    }
    // Without keeping the world pose, the same parent is taken, and every world
    // pose stays finite.
    sim.edit(|w| w.set_parent(child, Some(parents[0])))
        .map_err(text)?;
    let found = sim.world().require::<WorldPose>(child).0;
    let finite = matrix(found).iter().flatten().all(|v| v.is_finite());
    ensure!(finite, "under a flat parent the world pose is {found:?}");
    Ok(())
}

#[test]
fn keeping_the_world_pose_under_a_parent_with_no_inverse_is_refused_by_name() {
    keep_world_refuses_singular(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_keep_world_that_takes_a_singular_parent_is_refused() {
    refused(
        keep_world_refuses_singular(Some(Seed::Hier(HierFault::NoSingularCheck))),
        "was not refused",
    );
}

/// Keeping the world pose of a child whose world translation overflows is refused,
/// naming the child, with no parent as under one, and changes nothing.
fn keep_world_stays_finite(seed: Option<Seed>) -> Check {
    let mut sim = empty(seed)?;
    let far = pose([3e38, 0.0, 0.0], Quat::IDENTITY, [1.0; 3]);
    let (line, origin) = sim.edit(|w| (chain(w, &[far, far]), chain(w, &[Pose::IDENTITY])[0]));
    let child = line[1];
    let before = sim.hash();
    for to in [None, Some(origin)] {
        let found = sim.edit(|w| w.set_parent_keep_world(child, to));
        let Err(refusal) = found else {
            let local = sim.world().require::<Transform>(child).0;
            return Err(format!(
                "keeping the world of {child} under {to:?} was not refused, and wrote {local:?}"
            ));
        };
        ensure!(
            refusal == ParentRefused::NotFinite { child },
            "keeping the world of {child} under {to:?} gave {refusal:?}"
        );
        let message = refusal.to_string();
        ensure!(
            message.contains(&child.to_string()) && message.contains("`set_parent`"),
            "{message:?} does not name {child} and the fix"
        );
        ensure!(
            sim.world().parent(child) == Some(line[0]) && sim.hash() == before,
            "a refusal under {to:?} changed the links or the world"
        );
    }
    Ok(())
}

#[test]
fn keeping_a_world_pose_that_no_finite_transform_holds_is_refused_by_the_childs_name() {
    keep_world_stays_finite(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_keep_world_that_checks_finiteness_only_under_a_parent_is_refused() {
    refused(
        keep_world_stays_finite(Some(Seed::Hier(HierFault::FiniteUnderParentOnly))),
        "under None was not refused",
    );
}

/// A product under a large or a small finite scale is decomposed exactly: a half
/// turn under a parent scaled (2, 1, 1) times 1e20, and times 1e-20, tilted, is a
/// pose with no matrix, of the parent's rotation turned and the parent's scale.
fn extreme_scales(seed: Option<Seed>) -> Check {
    let mut sim = empty(seed)?;
    let half = Quat {
        x: 0.0,
        y: 0.0,
        z: 1.0,
        w: 0.0,
    };
    for size in [1e20f32, 1e-20] {
        let tilt = turn(Vec3::X, 30.0);
        let parent = pose([0.0; 3], tilt, [2.0 * size, size, size]);
        let child = pose([1.0, 2.0, 3.0], half, [1.0; 3]);
        let (found, m) = pair(&mut sim, parent, child);
        ensure!(
            m.is_none(),
            "under a scale of {size:e} a half turn has a world matrix"
        );
        let near = |a: f32, b: f32| (a - b).abs() <= 1e-5 * b.abs();
        let (s, t) = (found.scale, parent.transform(child.translation));
        let turned = found.rotation.dot(tilt * half).abs() >= 1.0 - 1e-6;
        let scaled = near(s.x, 2.0 * size) && near(s.y, size) && near(s.z, size);
        // Translations are compared divided by the scale, where their lengths are
        // finite (at 1e20 a length overflows, and infinity is not above infinity),
        // and the expected one is far enough from the origin that a lost
        // translation is not near it.
        let (f, t) = (found.translation * (1.0 / size), t * (1.0 / size));
        let finite = [f.x, f.y, f.z, t.x, t.y, t.z].iter().all(|c| c.is_finite());
        let moved = finite && (f - t).length() <= 1e-5 * t.length() && t.length() > 1.0;
        ensure!(
            turned && scaled && moved,
            "under a scale of {size:e} a half turn is posed {found:?}"
        );
    }
    Ok(())
}

#[test]
fn a_product_under_a_large_or_small_finite_scale_has_its_exact_pose() {
    extreme_scales(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_product_under_a_large_scale_posed_at_the_origin_is_refused() {
    refused(
        extreme_scales(Some(Seed::Hier(HierFault::FarScaleAtOrigin))),
        "under a scale of 1e20 a half turn is posed",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_decomposition_at_the_scale_it_has_is_refused() {
    refused(
        extreme_scales(Some(Seed::Hier(HierFault::UnscaledDecomposition))),
        "under a scale of 1e20 a half turn is posed",
    );
}
