//! What a renderer reads, in proportion to change: the looks a present changed, a
//! pose for every drawn thing, and a view's camera.

use exact_game_core::*;
use exact_game_drift::{start, Args, Drift, Reach, Seeded, Tint};
use std::collections::BTreeSet;

mod games;
use games::{text, Check, Orbit};

macro_rules! ensure {
    ($cond:expr, $($why:tt)+) => {
        if !$cond {
            return Err(format!($($why)+));
        }
    };
}

// Seeded faults and their refusal helper exist only while debug assertions are enabled.
#[cfg(debug_assertions)]
#[track_caller]
fn refused(check: Check, why: &str) {
    let found = check.expect_err("the check passed a seeded failure");
    assert!(
        found.contains(why),
        "refused, but not because {why:?}: {found}"
    );
}

fn inject(_sim: &Sim, _fault: Option<Fault>) {
    #[cfg(debug_assertions)]
    if let Some(fault) = _fault {
        _sim.inject(fault);
    }
}

// A consumer that interpolates reads after each of the two presents.

/// A game that spawns one entity with a transform on the tick its argument names.
struct Hatch;

impl Game for Hatch {
    type Args = u64;
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(_: &mut World, _: &u64) {}
    fn tick(w: &mut World, _: &Input, at: &u64) {
        if w.tick().0 == *at {
            w.spawn(Transform(math::Pose::IDENTITY));
        }
    }
}

/// Five ticks advanced at once, with a spawn on the first of the two that are
/// presented: a reader called after each present sees the break and the new pose
/// at its first call, and neither at its second.
fn each_present_is_read(fault: Option<Fault>) -> Check {
    let mut sim = Sim::new::<Hatch>(3, 1, Identity::default()).map_err(text)?;
    inject(&sim, fault);
    let (mut seen, mut since) = (Vec::new(), sim.world().revision());
    sim.advance_with(5, &Settings::default(), &mut |sim| {
        let (world, breaks) = (sim.world(), sim.looks().breaks().to_vec());
        let posed: Vec<Entity> = world.changed::<WorldPose>(since).collect();
        since = world.revision();
        seen.push((sim.tick(), breaks, posed));
    });
    ensure!(
        seen.len() == 2,
        "the reader was called after {} presents, not after each of two",
        seen.len()
    );
    let mut hatched = Vec::new();
    sim.world()
        .query::<&WorldPose>()
        .for_each_entity(|entity, _| hatched.push(entity));
    ensure!(
        hatched.len() == 1,
        "{} entities were spawned",
        hatched.len()
    );
    let first = (Tick(4), hatched.clone(), hatched);
    ensure!(
        seen == [first, (Tick(5), vec![], vec![])],
        "the reader saw {seen:?}"
    );
    // A reader that waits for `advance` to return has only the later present.
    let mut late = Sim::new::<Hatch>(3, 1, Identity::default()).map_err(text)?;
    late.advance(5, &Settings::default());
    ensure!(
        late.looks().breaks().is_empty() && late.hash() == sim.hash(),
        "`advance` is not `advance_with` with nothing to call"
    );
    Ok(())
}

#[test]
fn a_reader_called_after_each_present_sees_a_break_once_at_the_tick_it_happened() {
    each_present_is_read(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_reader_called_after_the_last_present_alone_is_refused() {
    refused(
        each_present_is_read(Some(Fault::ReadAfterLastPresent)),
        "the reader was called after 1 presents",
    );
}

// The looks a present changed.

/// A consumer of looks: the rows it holds, kept by reading what changed.
#[derive(Default)]
struct Mirror {
    since: u64,
    rows: BTreeSet<(Owner, u64)>,
}

impl Mirror {
    /// Reads what changed since the last read. Returns how many changes there
    /// were, or what was wrong with one.
    fn read(&mut self, looks: &Looks) -> Result<u64, String> {
        if looks.starts_over(self.since) {
            self.rows.clear();
        }
        let mut changes = 0;
        for c in looks.changes(self.since) {
            let (owner, change) = (c.owner(), c.change());
            let key = (owner.clone(), c.look());
            let known = match change {
                Change::Added => self.rows.insert(key),
                Change::Changed => self.rows.contains(&key),
                Change::Removed => self.rows.remove(&key),
            };
            ensure!(
                known,
                "{change:?} of {owner:?} does not follow what was read"
            );
            changes += 1;
        }
        self.since = looks.serial();
        Ok(changes)
    }

    /// Whether this consumer holds the rows one that starts now would.
    fn agrees(&self, looks: &Looks) -> Result<bool, String> {
        let mut fresh = Mirror::default();
        fresh.read(looks)?;
        Ok(fresh.rows == self.rows && self.rows.len() == looks.len())
    }
}

fn looks_changed_are_read_in_proportion(fault: Option<Fault>) -> Check {
    let settings = Settings::default();
    for n in [1_000u32, 8_000] {
        let mut sim = start(Args {
            bodies: n,
            movers: 100,
            clustered: false,
            drifters: 4,
            extra_roll: 0,
            seeded: Seeded::None,
        });
        sim.hold_confirmation();
        inject(&sim, fault);
        let (movers, mut mirror) = ((n as u64).div_ceil(100), Mirror::default());
        sim.present(&settings);
        let all = mirror.read(sim.looks())?;
        ensure!(
            all == sim.looks().len() as u64,
            "N = {n}: the first read yields {all} of {} rows",
            sim.looks().len()
        );
        for _ in 0..3 {
            sim.step(1);
            let report = sim.present(&settings);
            let changed = report.added + report.changed + report.removed;
            let read = mirror.read(sim.looks())?;
            // The bound, stated before the run: each mover's tint changes, and a
            // mover that crosses the line adds or removes its marker.
            ensure!(
                read == changed && (movers..=2 * movers).contains(&read),
                "N = {n}: a present changed {changed} looks of {movers} movers, and \
                 `changes` yields {read}"
            );
            ensure!(
                mirror.agrees(sim.looks())?,
                "N = {n}: a consumer fell behind"
            );
        }
        ensure!(
            mirror.read(sim.looks())? == 0,
            "N = {n}: a second read yields changes again"
        );
        // `advance` presents twice: a consumer that reads after it sees both.
        sim.advance(4, &settings);
        ensure!(
            !sim.looks().starts_over(mirror.since),
            "two presents start a consumer over"
        );
        ensure!(
            mirror.read(sim.looks())? >= 2 * movers,
            "N = {n}: an `advance` hid a present"
        );
        ensure!(
            mirror.agrees(sim.looks())?,
            "N = {n}: an `advance` left a consumer behind"
        );
        // Three presents unread: what the first removed is forgotten.
        for _ in 0..3 {
            sim.advance(1, &settings);
        }
        ensure!(
            sim.looks().starts_over(mirror.since),
            "a consumer three presents behind reads on"
        );
        mirror.read(sim.looks())?;
        ensure!(
            mirror.agrees(sim.looks())?,
            "N = {n}: starting over left a consumer behind"
        );
        // A restore empties the store, and its serial says so.
        let checkpoint = sim.checkpoint();
        sim.advance(2, &settings);
        mirror.read(sim.looks())?;
        sim.restore(&checkpoint).map_err(text)?;
        let looks = sim.looks();
        ensure!(
            looks.is_empty() && looks.serial() > mirror.since && looks.starts_over(mirror.since),
            "N = {n}: after a restore the look store holds {} rows at serial {}",
            looks.len(),
            looks.serial()
        );
        sim.advance(1, &settings);
        mirror.read(sim.looks())?;
        ensure!(
            mirror.agrees(sim.looks())?,
            "N = {n}: a restore left a consumer behind"
        );
    }
    Ok(())
}

#[test]
fn a_consumer_reads_the_looks_a_present_changed_at_two_sizes() {
    looks_changed_are_read_in_proportion(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_present_that_logs_the_looks_it_kept_is_refused() {
    refused(
        looks_changed_are_read_in_proportion(Some(Fault::LogKeptLooks)),
        "and `changes` yields",
    );
}

#[test]
fn a_row_is_read_with_its_value_before_for_an_entity_and_for_an_instance() {
    let settings = Settings::default();
    let mut sim = start(Args {
        movers: 1,
        ..Args::default()
    });
    sim.advance(2, &settings);
    let looks = sim.looks();
    let first = |mut bodies: Query<&exact_game_drift::Body>| bodies.iter().next().map(|(e, _)| e);
    let entity = first(sim.world().query()).unwrap();
    let (now, before) = looks.row::<Tint>(&Owner::Entity(entity)).unwrap();
    assert_eq!(Some(now), looks.get::<Tint>(entity));
    assert_eq!(before, looks.before::<Tint>(entity));
    assert!(before.is_some_and(|before| before != now));
    let (owner, marker) = looks.instances::<Tint>().next().unwrap();
    assert_eq!(looks.row::<Tint>(owner), Some((marker, None)));
    assert_eq!(looks.row::<exact_game_drift::Glow>(owner), None);
}

// A pose every drawn thing has.

fn orbit(bodies: u32, movers: u32) -> Result<Sim, String> {
    let args = Args {
        bodies,
        movers,
        ..Args::default()
    };
    Sim::new::<Orbit>(args, 1, Identity::default()).map_err(text)
}

type Posed = Vec<(Entity, math::Pose)>;

/// Every transform, and every world pose, by entity.
fn poses(sim: &Sim) -> (Posed, Posed) {
    let w = sim.world();
    let (mut transforms, mut world) = (Vec::new(), Vec::new());
    w.query::<&Transform>()
        .for_each_entity(|entity, transform| transforms.push((entity, transform.0)));
    w.query::<&WorldPose>()
        .for_each_entity(|entity, pose| world.push((entity, pose.0)));
    (transforms, world)
}

fn posed(sim: &Sim, when: &str) -> Check {
    let (transforms, world) = poses(sim);
    ensure!(
        transforms == world && !world.is_empty(),
        "{when}, {} world poses are not the {} transforms",
        world.len(),
        transforms.len()
    );
    Ok(())
}

fn world_poses_follow_transforms(fault: Option<Fault>) -> Check {
    for n in [1_000u32, 8_000] {
        let mut sim = orbit(n, 100)?;
        inject(&sim, fault);
        posed(&sim, "after setup")?;
        sim.step(2);
        let since = sim.world().revision();
        sim.reset_counters();
        sim.step(1);
        // The bound, stated before the run: parentless entities read Transform
        // directly (LLP 1183.005 P2), so zero rows are propagated while readers
        // still see the moved world poses marked.
        let (moved, c) = ((n as u64).div_ceil(100), sim.counters());
        ensure!(
            !Counters::COUNTED || c.rows_propagated() == 0,
            "N = {n}: a tick wrote {moved} parentless transforms and {} were propagated",
            c.rows_propagated()
        );
        let marked = sim.world().changed::<WorldPose>(since).count() as u64;
        ensure!(
            marked == moved,
            "N = {n}: {marked} world poses read as changed"
        );
        posed(&sim, "after a tick")?;
    }
    let mut idle = orbit(1_000, 0)?;
    idle.step(1);
    idle.reset_counters();
    idle.step(1);
    let propagated = idle.counters().rows_propagated();
    ensure!(propagated == 0, "an idle tick propagated {propagated} rows");

    let mut sim = orbit(1_000, 3)?;
    sim.hold_confirmation();
    sim.step(5);
    // A cache rebuilt from the transforms is the one the ticks kept.
    let kept = poses(&sim).1;
    sim.rebuild_derived();
    ensure!(
        poses(&sim).1 == kept,
        "a rebuilt world pose differs from the one the ticks kept"
    );
    let checkpoint = sim.checkpoint();
    let entity = kept[7].0;
    // Between ticks: one transform is taken off, one entity is given its first.
    let bare = sim.edit(|w| {
        w.remove::<Transform>(entity);
        w.spawn(())
    });
    ensure!(
        !sim.world().has::<WorldPose>(entity),
        "an entity with no transform kept its world pose"
    );
    sim.edit(|w| w.insert(bare, Transform(math::Pose::IDENTITY)));
    posed(&sim, "after an edit")?;
    sim.step(3);
    posed(&sim, "after ticks on an edited world")?;
    posed(
        &Sim::load::<Orbit>(&sim.save()).map_err(text)?,
        "in a loaded save",
    )?;
    let mut fork = sim.fork(ForkBudget { ticks: 2, bytes: 0 }).map_err(text)?;
    fork.step(2);
    posed(&fork, "in a fork")?;
    sim.restore(&checkpoint).map_err(text)?;
    ensure!(poses(&sim).1 == kept, "a restore left other world poses");
    sim.reset_counters();
    sim.step(1);
    let propagated = sim.counters().rows_propagated();
    ensure!(
        !Counters::COUNTED || propagated == 0,
        "the tick after a restore propagated {propagated} rows"
    );
    posed(&sim, "after a restore")
}

#[test]
fn a_world_pose_follows_its_transform_and_costs_the_rows_a_tick_wrote() {
    world_poses_follow_transforms(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_step_that_propagates_every_pose_is_refused() {
    refused(
        world_poses_follow_transforms(Some(Fault::PropagateEveryPose)),
        "a tick wrote 10 parentless transforms and 1000 were propagated",
    );
}

// A camera for a view.

/// Whether a type implements a trait, decided when the test is compiled.
macro_rules! implements {
    ($ty:ty: $($bound:tt)+) => {{
        #[allow(dead_code)]
        trait No {
            const YES: bool = false;
        }
        impl<T: ?Sized> No for T {}
        struct Probe<T: ?Sized>(std::marker::PhantomData<T>);
        #[allow(dead_code)]
        impl<T: ?Sized + $($bound)+> Probe<T> {
            const YES: bool = true;
        }
        <Probe<$ty>>::YES
    }};
}

fn a_view_has_a_camera(fault: Option<Fault>) -> Check {
    let mut sim = orbit(8, 1)?;
    inject(&sim, fault);
    let size = |width, height| Size { width, height };
    let (mut tall, mut wide) = (
        View::new(ViewId(0), size(390.0, 844.0), 3.0),
        View::new(ViewId(1), size(1440.0, 900.0), 2.0),
    );
    ensure!(
        tall.camera().is_none(),
        "a view that was never run has a camera"
    );
    sim.step(1);
    let saved = (sim.save(), sim.hash());
    sim.view(&mut tall, &Settings::default());
    sim.view(&mut wide, &Settings::default());
    let first = *tall.camera().ok_or("a view's camera is not set")?.0;
    let translation = math::Vec3::new(0.0, 1.0, 390.0);
    let lens = Lens::perspective(1.0, 0.1);
    ensure!(
        (first.pose.translation, first.lens) == (translation, lens),
        "the camera is {first:?}"
    );
    ensure!(
        tall.camera() == Some((&first, None)),
        "a camera set first has a value before"
    );
    let other = wide.camera().map(|(camera, _)| camera.lens);
    ensure!(
        other == Some(Lens::orthographic(10.0)),
        "another view's camera is {other:?}"
    );
    sim.view(&mut tall, &Settings::default());
    ensure!(
        tall.camera() == Some((&first, None)),
        "a camera set again as it was has a value before"
    );
    ensure!(
        saved == (sim.save(), sim.hash()),
        "a camera is in a save or a hash"
    );
    sim.step(1);
    sim.view(&mut tall, &Settings::default());
    let (now, before) = tall.camera().ok_or("a view's camera is not set")?;
    ensure!(
        now.pose.translation.y == 2.0 && before == Some(&first),
        "a camera that moved to {now:?} has the value before {before:?}"
    );
    // A game that sets no camera leaves the view without one.
    let drift = start(Args::default());
    drift.view(&mut tall, &Settings::default());
    ensure!(
        tall.camera().is_none(),
        "a view kept a camera its game did not set"
    );
    Ok(())
}

#[test]
fn a_view_reads_its_camera_with_the_value_before_and_saves_none_of_it() {
    a_view_has_a_camera(None).unwrap();
    assert!(!implements!(Camera: Data) && !implements!(Lens: Data));
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_camera_that_keeps_no_value_before_is_refused() {
    refused(
        a_view_has_a_camera(Some(Fault::CameraForgetsBefore)),
        "has the value before None",
    );
}

// A scope reruns when a derived component it reads changed.

fn at(x: f32) -> math::Pose {
    math::Pose {
        translation: math::Vec3::new(x, 0.0, 0.0),
        ..math::Pose::IDENTITY
    }
}

/// Entities with a derived component the game keeps, each shown by a scope over it.
struct Shown;

impl Game for Shown {
    type Args = u32;
    fn registration() -> Registration {
        Drift::registration()
    }
    fn setup(w: &mut World, bodies: &u32) {
        for i in 0..*bodies {
            w.spawn(Reach { distance: i as f32 });
        }
    }
    fn tick(_: &mut World, _: &Input, _: &u32) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Reach>(w, |_, reach, out| {
            out.look(Tint([reach.distance, 0.0, 0.0]));
        });
    }
}

/// A derived component of five entities is written, and nothing that is saved: the
/// next present reruns five scopes, among 64 entities and among 512.
fn a_derived_change_reruns_its_scopes(fault: Option<Fault>) -> Check {
    const CHANGED: u64 = 5;
    for bodies in [64u32, 512] {
        let mut sim = Sim::new::<Shown>(bodies, 1, Identity::default()).map_err(text)?;
        inject(&sim, fault);
        let settings = Settings::default();
        sim.present(&settings);
        let mut entities = Vec::new();
        sim.world()
            .query::<&Reach>()
            .for_each_entity(|entity, _| entities.push(entity));
        let spread = entities.into_iter().step_by(bodies as usize / 5);
        let moved: Vec<Entity> = spread.take(CHANGED as usize).collect();
        let saved = sim.hash();
        sim.edit(|w| {
            for entity in &moved {
                w.require_mut::<Reach>(*entity).distance = -1.0;
            }
        });
        ensure!(sim.hash() == saved, "the change was to saved state");
        let report = sim.present(&settings);
        ensure!(
            report.scopes_rerun == CHANGED,
            "{} scopes reran for {CHANGED} entities of {bodies} whose derived row alone changed",
            report.scopes_rerun
        );
        let shown =
            |entity: &Entity| sim.looks().get::<Tint>(*entity) == Some(&Tint([-1.0, 0.0, 0.0]));
        ensure!(
            moved.iter().all(shown),
            "a scope kept the look of the row before"
        );
        let again = sim.present(&settings);
        ensure!(
            again.scopes_rerun == 0,
            "a present with no change reran a scope"
        );
    }
    Ok(())
}

#[test]
fn a_scope_over_a_derived_component_reruns_when_that_alone_changed_at_two_sizes() {
    a_derived_change_reruns_its_scopes(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_present_that_skips_derived_marks_or_reruns_every_scope_is_refused() {
    let skipped = a_derived_change_reruns_its_scopes(Some(Fault::PresentSkipsDerived));
    refused(skipped, "0 scopes reran for 5 entities of 64");
    let every = a_derived_change_reruns_its_scopes(Some(Fault::RerunEveryScope));
    refused(every, "64 scopes reran for 5 entities of 64");
}

// A reader called after each present runs a view.

/// One entity that moves each tick, and a camera at its world pose.
struct Chase;

impl Game for Chase {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(w: &mut World, _: &()) {
        w.spawn(Transform(at(0.0)));
    }
    fn tick(w: &mut World, _: &Input, _: &()) {
        w.query::<&mut Transform>()
            .for_each(|mut transform| transform.0.translation.x += 1.0);
    }
    fn view(w: &Read, v: &mut ViewTick) {
        let pose = w.query::<&WorldPose>().one().1 .0;
        v.camera(Camera::new(pose, Lens::orthographic(10.0)));
    }
}

#[test]
fn a_reader_runs_a_view_after_each_present_and_its_camera_follows_a_moving_entity() {
    let mut sim = Sim::new::<Chase>((), 1, Identity::default()).unwrap();
    let (mut view, mut seen) = (View::default(), Vec::new());
    sim.advance_with(4, &Settings::default(), &mut |sim| {
        sim.view(&mut view, &Settings::default());
        seen.push(view.camera().map(|(camera, _)| camera.pose.translation.x));
    });
    assert_eq!(seen, [Some(3.0), Some(4.0)]);
}

/// A view is told from another by the id its host gave it, whatever else they
/// share; the engine numbers none.
#[test]
fn a_view_keeps_the_id_its_host_gave_it() {
    let size = Size {
        width: 320.0,
        height: 200.0,
    };
    let (one, other) = (
        View::new(ViewId(7), size, 1.0),
        View::new(ViewId(9), size, 1.0),
    );
    assert_eq!((one.id(), other.id()), (ViewId(7), ViewId(9)));
    assert_eq!(View::default().id(), ViewId(0));
    let sim = Sim::new::<Chase>((), 1, Identity::default()).unwrap();
    let mut seen = View::new(ViewId(7), size, 1.0);
    sim.view(&mut seen, &Settings::default());
    assert_eq!(seen.id(), ViewId(7), "a run of `view` changes a view's id");
}

/// A host reads a view's size in pixels without running the game's `view`, and
/// `view` is told the same size.
#[test]
fn a_view_states_its_size_in_pixels_rounded_to_the_nearest() {
    let size = |width, height| Size { width, height };
    let pixels =
        |width, height, scale| View::new(ViewId(0), size(width, height), scale).size_pixels();
    assert_eq!(pixels(390.0, 844.0, 3.0), [1170, 2532]);
    assert_eq!(pixels(120.0, 200.0, 2.0), [240, 400]);
    // 100.4 points at 1.5 pixels a point are 150.6 pixels, and 33.3 are 49.95.
    assert_eq!(pixels(100.4, 33.3, 1.5), [151, 50]);
    assert_eq!(View::default().size_pixels(), [0, 0]);
}

// A reader learns of a removed row by its mark.

/// Twelve entities scattered through a world change between two reads: a third
/// move, a third lose their transform and a third are despawned. A reader is
/// given those twelve rows of `WorldPose`, in order, each with whether it still
/// holds a pose, whatever the size of the world; `changed` gives the four that do.
#[test]
fn the_marked_rows_of_a_component_are_the_written_and_the_removed_at_two_sizes() {
    const K: u32 = 12;
    for n in [1_000u32, 64_000] {
        let mut sim = orbit(n, 0).unwrap();
        sim.step(1);
        let since = sim.world().revision();
        let mut all = Vec::new();
        sim.world()
            .query::<&WorldPose>()
            .for_each_entity(|entity, _| all.push(entity));
        let touched: Vec<Entity> = (0..K).map(|i| all[(i * (n / K)) as usize]).collect();
        sim.edit(|w| {
            for (i, entity) in touched.iter().enumerate() {
                match i % 3 {
                    0 => w.require_mut::<Transform>(*entity).0.translation.y += 1.0,
                    1 => drop(w.remove::<Transform>(*entity)),
                    _ => drop(w.despawn(*entity)),
                }
            }
        });
        let world = sim.world();
        let marked: Vec<(u32, bool)> = world.marked::<WorldPose>(since).collect();
        let rows = touched.iter().enumerate();
        let want: Vec<(u32, bool)> = rows.map(|(i, entity)| (entity.index, i % 3 == 0)).collect();
        assert_eq!(marked, want, "N = {n}: the rows marked");
        let still: Vec<u32> = world.changed::<WorldPose>(since).map(|e| e.index).collect();
        let kept = want.iter().filter(|row| row.1).map(|row| row.0);
        assert_eq!(still, kept.collect::<Vec<u32>>(), "N = {n}");
        assert_eq!(world.marked::<WorldPose>(world.revision()).count(), 0);
    }
}
