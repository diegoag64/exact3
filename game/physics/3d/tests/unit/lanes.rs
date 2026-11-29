//! Lanes against the scalar row they stand for, on generated groups and on whole
//! worlds, bit for bit.
use super::*;
use crate::fallback_tests::common::{measured_pile, pile_floor, scene, stack, Sim};

/// A small deterministic generator.
struct Mix(u64);
impl Mix {
    fn next(&mut self) -> f32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 40) as f32 / (1u64 << 24) as f32) * 2. - 1.
    }
}

/// `len` contact rows over distinct bodies, as a batch holds them: each row's low
/// end is dynamic, rotation-locked dynamic, static, or kinematic with negative
/// zeros in its velocity, by `case`; points of every count, open and closed gaps,
/// swept and frictionless rows.
fn group(m: &mut Mix, len: usize, case: usize) -> (Vec<Row>, Vec<Body>) {
    let bodies: Vec<Body> = (0..2 * len)
        .map(|i| {
            let mut b = Body::default();
            let low = i % 2 == 1;
            let kind = if low { (case + i / 2) % 4 } else { 0 };
            b.rigid.motion_kind = match kind {
                2 => 0,
                3 => 1,
                _ => 2,
            };
            b.rot =
                Quat::from_axis_angle(V::new(m.next(), 1., m.next()).normalize_or_zero(), m.next());
            if b.dynamic() {
                b.mass.inv_mass = 0.5 + m.next().abs();
                if kind != 1 {
                    let inertia = [2., 3., 4., 0.5 * m.next(), 0.25 * m.next(), -0.5 * m.next()];
                    b.inertia = world_inv_inertia(b.rot, inertia);
                }
            }
            let moving = if b.rigid.motion_kind == 0 { 0. } else { 1. };
            b.v = V::new(m.next(), m.next(), m.next()) * moving;
            b.spin = V::new(m.next(), m.next(), m.next()) * moving;
            if kind == 3 {
                b.v = V::new(-0., m.next(), -0.);
                b.spin = V::new(-0., -0., -0.);
            }
            b.p = V::new(m.next(), m.next(), m.next());
            b
        })
        .collect();
    let mut rows = Vec::new();
    for k in 0..len {
        let (high, low) = (2 * k, 2 * k + 1);
        let n = V::new(m.next() * 0.3, 1., m.next() * 0.3).normalize_or_zero();
        let (t, u) = tangent_basis_3d(n);
        let mut r = Row {
            ids: [low, high],
            n,
            mu: if m.next() > -0.6 { m.next().abs() } else { 0. },
            count: 1 + (case + k) % 4,
            basis: [t, u],
            swept: m.next() > 0.5,
            coeff: Some(SoftCoeffs::compute(1. / 240., 30., 1.)),
            ..Default::default()
        };
        for i in 0..r.count {
            let arm = V::new(m.next(), 0.4 * m.next(), m.next());
            let depth = 0.02 * m.next();
            r.anchors[0][i] = unrotate(bodies[low].rot, arm);
            r.anchors[1][i] = unrotate(bodies[high].rot, arm - n * depth);
            r.j[i] = if m.next() > 0. { m.next().abs() } else { 0. };
            r.t[i] = [0.1 * m.next(), 0.1 * m.next()];
        }
        r.prepare();
        r.refresh(&bodies, PhysicsConfig::default().slop);
        rows.push(r);
    }
    (rows, bodies)
}

/// Every bit a lane writes but a zero's sign and a NaN's payload (D3).
fn bits(rows: &[Row], bodies: &[Body]) -> Vec<u32> {
    let same = |x: f32| {
        if x.is_nan() {
            f32::NAN.to_bits()
        } else {
            norm_zero(x).to_bits()
        }
    };
    let mut out = Vec::new();
    for r in rows {
        out.extend(r.j.map(same));
        out.extend(r.t.iter().flat_map(|t| t.map(same)));
        out.extend(r.points.iter().map(|p| u32::from(p.responded)));
    }
    for b in bodies {
        out.extend([b.v, b.spin].iter().flat_map(|v| [v.x, v.y, v.z].map(same)));
    }
    out
}

/// The cases whose lanes differ from the scalar rows, and the visits counted: each
/// case a group of two, three or four rows in turn.
fn compare<const SEED: bool>(cases: usize) -> (u64, u64) {
    let (c, h) = (PhysicsConfig::default(), 1. / 240.);
    let mut m = Mix(7);
    let (mut differ, mut visits) = (0, 0);
    for case in 0..cases {
        let (rows, bodies) = group(&mut m, 2 + case % 3, case);
        for relax in [false, true] {
            let (mut scalar, mut sb) = (rows.clone(), bodies.clone());
            let (mut wide, mut wb) = (rows.clone(), bodies.clone());
            let solve = |r: &mut Row, b: &mut [Body]| {
                if relax {
                    r.solve::<true>(b, c, h)
                } else {
                    r.solve::<false>(b, c, h)
                }
            };
            let expected: u64 = scalar.iter_mut().map(|r| solve(r, &mut sb)).sum();
            let mut pack = Pack::default();
            let group: Vec<usize> = (0..rows.len()).collect();
            pack.fill(&wide, &group, &wb);
            let got = kernel::<SEED>(&pack, &mut wide, &mut wb, (c, h), relax);
            assert_eq!(got, expected, "lane visits");
            visits += got;
            differ += u64::from(bits(&scalar, &sb) != bits(&wide, &wb));
        }
    }
    (differ, visits)
}

#[test]
fn lanes_equal_the_scalar_rows_on_each_pack_length_and_endpoint_kind() {
    // Twelve groups: each length four times, each low end kind three times.
    let (differ, visits) = compare::<false>(12);
    assert_eq!(differ, 0, "lanes differ from the scalar rows");
    assert!(
        visits >= 12 * 2 * 2,
        "generated groups exercised {visits} visits"
    );
}

#[test]
fn seeded_reassociated_lanes_are_refused() {
    let (differ, _) = compare::<true>(12);
    assert!(differ > 0, "a reassociated right side went unnoticed");
}

#[test]
#[ignore = "the repeated sweep runs hourly"]
fn lanes_equal_the_scalar_rows_on_generated_groups() {
    let (differ, visits) = compare::<false>(1500);
    assert_eq!(differ, 0, "lanes differ from the scalar rows");
    assert!(
        visits >= 1500 * 2 * 2,
        "generated groups exercised {visits} visits"
    );
}

/// Two copies of a world, one through the row walk, save the same bytes after
/// every tick, `edit` applied to both before each.
fn same_saves(build: impl Fn(&mut World), ticks: usize, edit: impl Fn(&mut World, usize)) {
    let mut wide = scene();
    let mut scalar = scene();
    wide.edit(&build);
    scalar.edit(&build);
    scalar.edit(|w| w.capability_mut::<Physics3D>().state.2.scalar = true);
    let mut grouped = 0;
    for tick in 0..ticks {
        wide.edit(|w| edit(w, tick));
        scalar.edit(|w| edit(w, tick));
        wide.step(1);
        scalar.step(1);
        assert!(wide.save() == scalar.save(), "tick {tick} saves differ");
        let state = |s: &mut Sim| s.edit(|w| w.capability::<Physics3D>().state.2.wide);
        assert!(
            state(&mut wide) && !state(&mut scalar),
            "each copy takes its walk"
        );
        grouped += wide.edit(|w| w.capability::<Physics3D>().state.2.packs.len());
    }
    assert!(grouped > 0, "no rows ran through lanes");
    let report = |s: &mut Sim| tool_report(s).report;
    assert!(report(&mut wide).manifolds > 0, "the world has contacts");
}

#[test]
fn boxes_sharing_a_kinematic_floor_save_the_same_bytes_wide_and_scalar() {
    same_saves(
        |w| {
            let (floor, _) = stack(w, 1, 2, true);
            pile_floor(w, floor, 0);
        },
        3,
        |_, _| {},
    );
}

#[test]
#[ignore = "release pile comparison runs hourly"]
fn the_measured_pile_saves_the_same_bytes_wide_and_scalar() {
    // The benchmark's diagonal pile, floor edit and all, for its warm-up ticks.
    let floor = std::cell::Cell::new(None);
    same_saves(
        |w| floor.set(Some(measured_pile(w).0)),
        120,
        |w, tick| pile_floor(w, floor.get().unwrap(), tick),
    );
}

#[test]
fn the_row_walk_runs_where_the_batched_walk_would_not_fit() {
    let walk = |limit: u32| {
        let mut sim = scene();
        sim.edit(|w| {
            stack(w, 1, 2, true);
            w.resource_mut::<Limits>().max_scratch_bytes = limit;
        });
        let ok = sim.edit(step).is_ok();
        sim.edit(|w| {
            let s = &w.capability::<Physics3D>().state.2;
            (ok, s.wide, s.rows.len(), s.room)
        })
    };
    // What the step charges, as before batches: the limit less the room it left.
    let limit = 64 << 20;
    let (ok, wide, rows, [room, need]) = walk(limit);
    assert!(
        ok && wide && rows > 0,
        "a roomy limit takes the batched walk"
    );
    let charged = (u64::from(limit) - room) as u32;
    assert!(
        !walk(charged - 1).0,
        "a byte less than the charge is refused"
    );
    let (ok, wide, ..) = walk(charged);
    assert!(ok && !wide, "the least admitted limit takes the row walk");
    let (ok, wide, ..) = walk(charged + need as u32 - 1);
    assert!(
        ok && !wide,
        "a byte short of the batched walk takes the row walk"
    );
    let (ok, wide, ..) = walk(charged + need as u32);
    assert!(ok && wide, "room for the batched walk takes it");
}

#[test]
fn portable_strides_cover_the_batched_walk() {
    use core::mem::size_of;
    assert!(size_of::<Row>() as u64 <= ROW_BYTES);
    assert!(size_of::<Group>() as u64 <= GROUP_BYTES);
    assert!(size_of::<Pack>() as u64 <= PACK_BYTES);
    assert!(size_of::<(u32, u32)>() as u64 <= 8);
}

/// A world that registers no rolling resistance pays nothing for it: nothing
/// is kept beside its rows, its rows are charged the stride without rolling
/// state, and its pile takes the batched walk.
#[test]
fn an_ordinary_world_carries_no_rolling_state() {
    let mut sim = scene();
    sim.edit(|w| stack(w, 1, 2, true));
    sim.edit(step).unwrap();
    let (rolling, rolls, rows, wide) = sim.edit(|w| {
        let s = &w.capability::<Physics3D>().state.2;
        (s.rolling, s.rolls.len(), s.rows.len(), s.wide)
    });
    assert!(rows > 0 && wide, "{rows} rows, batched {wide}");
    assert!(!rolling && rolls == 0, "{rolls} rolling entries");
    assert_eq!(ROW_BYTES, 832, "the ordinary row's charge");
}
