//! Breaks (check 7): an epoch that presentation reads and a tick cannot, which starts
//! over at a restore and a load; and the interpolation between two poses.

use super::*;

fn epochs(sim: &Sim) -> Vec<(Entity, u32)> {
    let w = sim.world();
    entities(sim)
        .into_iter()
        .map(|e| (e, w.pose_epoch(e)))
        .collect()
}

/// The entities whose epoch differs between two readings.
fn broken(before: &[(Entity, u32)], after: &[(Entity, u32)]) -> Vec<Entity> {
    let after: BTreeMap<Entity, u32> = after.iter().copied().collect();
    let differs = |(e, epoch): &&(Entity, u32)| after.get(e) != Some(epoch);
    before.iter().filter(differs).map(|(e, _)| *e).collect()
}

fn breaks(seed: Option<Seed>) -> Check {
    let mut sim = forest(30)?;
    inject(&sim, seed);
    let all = entities(&sim);
    let tree = |k: usize| all[k * 10..k * 10 + 10].to_vec();

    sim.present(&Settings::default());
    let before = epochs(&sim);
    sim.edit(|w| w.teleport(all[0]));
    let found = broken(&before, &epochs(&sim));
    ensure!(
        found == tree(0),
        "a teleport of a root broke {found:?}, not its tree"
    );
    sim.present(&Settings::default());
    ensure!(
        sim.looks().breaks().len() == 10,
        "a present after a teleport of a root of ten reports {} breaks",
        sim.looks().breaks().len()
    );

    let before = epochs(&sim);
    plan(&mut sim, &[all[19]], false);
    sim.step(1);
    let found = broken(&before, &epochs(&sim));
    ensure!(found.is_empty(), "a plain move broke {found:?}");

    let before = epochs(&sim);
    sim.edit(|w| w.set_parent(all[19], Some(all[20])))
        .map_err(text)?;
    let found = broken(&before, &epochs(&sim));
    ensure!(
        found == [all[19]],
        "a reparent broke {found:?}, not the leaf"
    );

    // Keeping its world pose, a child of three moves under another root.
    let world = |sim: &Sim, e: Entity| matrix(sim.world().require::<WorldPose>(e).0);
    let kept: Vec<M4> = [21, 22, 23].map(|i| world(&sim, all[i])).to_vec();
    let before = epochs(&sim);
    sim.edit(|w| w.set_parent_keep_world(all[21], Some(all[0])))
        .map_err(text)?;
    for (i, was) in [21, 22, 23].into_iter().zip(kept) {
        let off = distance(world(&sim, all[i]), was);
        ensure!(off < 1e-4, "keeping its world, {} moved by {off}", all[i]);
    }
    let found = broken(&before, &epochs(&sim));
    ensure!(
        found == all[21..24],
        "a reparent keeping the world broke {found:?}"
    );

    // A spawn breaks, and so does a reused index: its epoch is not its last one's.
    let first = sim.edit(|w| w.spawn((Transform(Pose::IDENTITY), Node(5))));
    let epoch = sim.world().pose_epoch(first);
    ensure!(epoch != 0, "a spawn did not break");
    let second = sim.edit(|w| {
        w.despawn(first);
        w.spawn((Transform(Pose::IDENTITY), Node(5)))
    });
    ensure!(second.index == first.index, "the index was not reused");
    let again = sim.world().pose_epoch(second);
    ensure!(again != epoch, "a reused index kept epoch {epoch}");
    ensure!(
        sim.world().pose_epoch(first) == 0,
        "a despawned handle reads epoch {}",
        sim.world().pose_epoch(first)
    );
    Ok(())
}

#[test]
fn a_teleport_breaks_its_subtree_and_a_plain_move_breaks_nothing() {
    breaks(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_break_of_the_entity_alone_is_refused() {
    refused(
        breaks(Some(Seed::Hier(HierFault::BreakEntityAlone))),
        "a teleport of a root broke",
    );
}

/// After a restore, a load and an open, every epoch is zero and the store says
/// it started over; no serial given out before survives.
fn epochs_start_over(seed: Option<Seed>) -> Check {
    let mut sim = forest(30)?;
    inject(&sim, seed);
    sim.hold_confirmation();
    let all = entities(&sim);
    let zero = |sim: &Sim, what: &str| -> Check {
        let held: Vec<(Entity, u32)> = epochs(sim).into_iter().filter(|(_, n)| *n != 0).collect();
        ensure!(
            held.is_empty(),
            "after {what}, {} entities read an epoch from before it, as {:?}",
            held.len(),
            held.first()
        );
        let w = sim.world();
        ensure!(
            w.epochs_start_over(Revision(0)) && !w.epochs_start_over(w.revision()),
            "after {what}, the epochs do not say they started over"
        );
        Ok(())
    };
    ensure!(
        epochs(&sim).iter().all(|(_, n)| *n != 0),
        "a spawn in setup did not break"
    );
    sim.step(1);
    let checkpoint = sim.checkpoint();
    let since = sim.world().revision();
    ensure!(
        !sim.world().epochs_start_over(since),
        "the epochs started over with no restore"
    );
    sim.edit(|w| w.teleport(all[0]));
    sim.step(2);
    sim.restore(&checkpoint).map_err(text)?;
    ensure!(
        sim.world().epochs_start_over(since),
        "a restore did not say the epochs start over"
    );
    zero(&sim, "a restore")?;
    // The same teleport again: its serial is the first after the restore.
    sim.edit(|w| w.teleport(all[0]));
    let found: Vec<u32> = epochs(&sim).into_iter().map(|(_, n)| n).collect();
    let expected: Vec<u32> = (0..30).map(|i| (i < 10) as u32).collect();
    ensure!(
        found == expected,
        "a teleport after a restore gave the epochs {found:?}"
    );
    zero(&Sim::load::<Forest>(&sim.save()).map_err(text)?, "a load")?;
    zero(&sim.checkpoint().open(), "an open")?;
    Ok(())
}

#[test]
fn the_epochs_start_over_at_a_restore_a_load_and_an_open() {
    epochs_start_over(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_epochs_that_survive_a_restore_are_refused() {
    refused(
        epochs_start_over(Some(Seed::Hier(HierFault::EpochsSurviveRestore))),
        "after a restore, 30 entities read an epoch from before it",
    );
}

type Between = fn(Pose, Pose, f32, bool) -> Pose;

fn negated(q: Quat) -> Quat {
    Quat {
        x: -q.x,
        y: -q.y,
        z: -q.z,
        w: -q.w,
    }
}

/// The rotation halfway through a turn, given as either of its two quaternions,
/// is the turn's half along the short arc up to 120 degrees, and the turn's end
/// past it.
fn interpolation(between: Between) -> Check {
    let at = |r: Quat| pose([0.0; 3], r, [1.0; 3]);
    let a = at(Quat::IDENTITY);
    // Exactly 120 degrees: the half-angle's cosine is one half.
    let third = Quat {
        x: 0.0,
        y: 0.0,
        z: 0.75f32.sqrt(),
        w: 0.5,
    };
    let turning = [
        ("100 degrees", turn(Vec3::Z, 100.0), turn(Vec3::Z, 50.0)),
        ("120 degrees", third, turn(Vec3::Z, 60.0)),
    ];
    for (what, q, half) in turning {
        for (given, b) in [("q", q), ("-q", negated(q))] {
            let mid = between(a, at(b), 0.5, false);
            ensure!(
                mid.rotation.dot(half).abs() > 0.9999,
                "halfway through a turn of {what} given as {given} is {:?}, not half of it \
                 the short way",
                mid.rotation
            );
        }
    }
    let half_turn = Quat {
        x: 0.0,
        y: 0.0,
        z: 1.0,
        w: 0.0,
    };
    for (what, b) in [
        ("140 degrees", turn(Vec3::Z, 140.0)),
        ("180 degrees as q", half_turn),
        ("180 degrees as -q", negated(half_turn)),
    ] {
        for phase in [0.0, 0.25, 0.5, 1.0] {
            let snapped = between(a, at(b), phase, false);
            ensure!(
                snapped.rotation == b,
                "a turn of {what}, over {} radians, is drawn turning at {phase}",
                Pose::MAX_DRAWN_TURN
            );
        }
    }
    let near = pose([2.0, 0.0, 0.0], turn(Vec3::Z, 100.0), [3.0; 3]);
    let mid = between(a, near, 0.5, false);
    ensure!(
        mid.translation == Vec3::new(1.0, 0.0, 0.0) && mid.scale == Vec3::splat(2.0),
        "halfway, the translation and scale are {:?} and {:?}",
        mid.translation,
        mid.scale
    );
    ensure!(
        between(a, near, 0.5, true) == near,
        "after a break the pose is not the newer one"
    );
    Ok(())
}

#[test]
fn rotation_takes_the_short_arc_under_the_stated_angle_and_snaps_over_it() {
    interpolation(Pose::between).unwrap();
}

#[test]
fn seeded_an_interpolation_with_no_hemisphere_correction_is_refused() {
    refused(
        interpolation(Pose::between_unsigned),
        "halfway through a turn of 100 degrees given as -q",
    );
}

/// `between` brings each rotation to length one first, after a break as across a
/// continuous tick: a multiple of a rotation is drawn as that rotation, and a
/// rotation of no length as none.
fn admitted(between: Between) -> Check {
    let at = |r: Quat| pose([0.0; 3], r, [1.0; 3]);
    let a = at(Quat::IDENTITY);
    let q = turn(Vec3::X, 80.0);
    let doubled = Quat {
        x: q.x * 2.0,
        y: q.y * 2.0,
        z: q.z * 2.0,
        w: q.w * 2.0,
    };
    for broke in [false, true] {
        let unit = between(a, at(q), 0.5, broke).rotation;
        let twice = between(a, at(doubled), 0.5, broke).rotation;
        ensure!(
            (twice.length() - 1.0).abs() <= 1e-5 && unit.dot(twice) > 0.99999,
            "with a break {broke}, a rotation of length 2 is drawn {twice:?}, not {unit:?}"
        );
        let none = between(a, at(Quat::default()), 0.5, broke).rotation;
        ensure!(
            none.dot(Quat::IDENTITY) > 0.99999,
            "with a break {broke}, no rotation is drawn as {none:?}"
        );
    }
    Ok(())
}

#[test]
fn between_draws_a_rotation_not_of_length_one_as_the_rotation_it_is() {
    admitted(Pose::between).unwrap();
}

#[test]
fn seeded_a_break_drawn_at_the_length_it_has_is_refused() {
    refused(
        admitted(Pose::between_as_given),
        "with a break true, a rotation of length 2 is drawn",
    );
}
