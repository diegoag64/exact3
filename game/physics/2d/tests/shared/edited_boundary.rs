use super::{common::*, edit_tier::*, fixture::*};
/// Runs every edit asleep and awake, compares the live, forked and loaded next
/// steps, and returns the rows whose paths differ. `seeded` loads a save with
/// the owed record left out.
fn compare(seeded: bool) -> Vec<String> {
    let mut differ = Vec::new();
    for (name, edit) in edits() {
        for asleep in [false, true] {
            let mut live = scene();
            let fixture = live.edit(|w| {
                let mut config = w.resource_mut::<PhysicsConfig>();
                config.quiet_ticks = if asleep { 2 } else { u16::MAX.into() };
                drop(config);
                Fixture::new(w, name.ends_with("_target"))
            });
            live.step(4);
            for e in [fixture.passenger, fixture.bob] {
                let flags = live.world().get::<Velocity>(e).unwrap().flags;
                assert_eq!(flags & FLAG_ASLEEP != 0, asleep, "{name} start");
            }
            assert!(!live.world().resource::<TouchingSet>().0.is_empty());
            let seed = *live.world().get::<JointImpulse>(fixture.joint).unwrap();
            assert_ne!(seed.impulse, 0., "{name} joint carries a saved impulse");
            assert!(
                owed(&mut live) == Owed::default(),
                "{name} owes nothing before the edit"
            );
            live.edit(|w| edit(w, &fixture));
            let record = owed(&mut live);
            let mut save = live.save();
            if seeded && record != Owed::default() {
                save = without_owed(&save, &record);
            }
            let budget = exact_game_core::ForkBudget {
                ticks: 1,
                bytes: 1 << 16,
            };
            let mut fork = live.fork(budget).unwrap();
            let mut loaded = Sim::load::<Scene>(&save).unwrap();
            if !seeded {
                assert_eq!(owed(&mut loaded), record, "{name} loaded record");
                assert_eq!(loaded.hash(), live.hash(), "{name} hash before the step");
            }
            live.step(1);
            fork.step(1);
            loaded.step(1);
            let state = if asleep { "asleep" } else { "awake" };
            let id = format!("{TIER}_{name}_{state}");
            let woken = wake_set(&live, &fixture);
            if name.ends_with("inactive_target") && asleep {
                let passenger = woken.0.iter().find(|n| n.0 == "passenger");
                assert_eq!(
                    passenger,
                    Some(&("passenger", Some(true))),
                    "{id} wakes nothing"
                );
            }
            let mut equal = true;
            for (path, other) in [("forked", &mut fork), ("loaded", &mut loaded)] {
                let same = other.hash() == live.hash() && wake_set(other, &fixture) == woken;
                println!(
                    "{id} {path} {} {:#018x} {:#018x}",
                    if same { "matches" } else { "diverges" },
                    live.hash(),
                    other.hash()
                );
                equal &= same;
            }
            assert!(
                owed(&mut live) == Owed::default(),
                "{id} owes nothing after the step"
            );
            if !equal {
                differ.push(id);
            }
        }
    }
    differ
}

#[test]
fn pending_edits_compare_live_forked_and_reloaded_next_steps() {
    let differ = compare(false);
    assert!(
        differ.is_empty(),
        "an edit's next step differs after a fork or a load: {differ:?}"
    );
}

/// The edits whose owed record a load needs: without it, each of these rows
/// differs, and the seeded run names each.
const OWED: [&str; 14] = [
    "joint_anchors_asleep",
    "joint_length_awake",
    "joint_length_asleep",
    "joint_frequency_asleep",
    "collider_shape_asleep",
    "collider_material_asleep",
    "collider_filter_asleep",
    "body_mass_awake",
    "body_mass_asleep",
    "body_type_asleep",
    "add_body_asleep",
    "remove_body_asleep",
    "add_joint_asleep",
    "remove_joint_asleep",
];

#[test]
fn seeded_save_without_the_owed_record_diverges_on_each_owed_row() {
    let differ = compare(true);
    let missed: Vec<_> = OWED
        .iter()
        .map(|id| format!("{TIER}_{id}"))
        .filter(|id| !differ.contains(id))
        .collect();
    assert!(
        missed.is_empty(),
        "the owed record is not what these rows need: {missed:?}"
    );
    println!("without the owed record: {differ:?}");
}

/// Names the edit that writes each field of a row, by a destructuring that
/// names every field: a field the row gains with no edit does not compile.
macro_rules! fields {
    ($row:ident { $($field:ident => $edit:literal),* $(,)? }) => {{
        let $row { $($field: _),* } = <$row>::default();
        [$((concat!(stringify!($row), ".", stringify!($field)), $edit)),*]
    }};
}

/// Which edit writes each field of every row and resource the edits write.
/// A reserved field is written by none.
fn field_writers() -> Vec<(&'static str, &'static str)> {
    let mut all = Vec::new();
    all.extend(fields!(Joint {
        endpoints => "joint_endpoints",
        anchors => "joint_anchors",
        rest_length => "joint_length",
        hertz => "joint_frequency",
        damping_ratio => "joint_damping",
    }));
    all.extend(fields!(Rigid {
        motion_kind => "body_type",
        ccd_mode => "body_ccd",
        reserved => "none",
        gravity_scale => "body_gravity_scale",
        linear_damping => "body_damping",
        angular_damping => "body_damping",
    }));
    all.extend(fields!(Mass {
        local_centre => "body_centre",
        inv_mass => "body_mass",
        inv_inertia => "body_inertia",
    }));
    all.extend(fields!(Forces {
        force => "force",
        torque => "torque",
    }));
    all.extend(fields!(Velocity {
        linear => "velocity",
        angular => "spin",
        quiet_ticks => "velocity",
        flags => "velocity",
    }));
    all.extend(fields!(Material {
        friction => "collider_material",
        restitution => "collider_restitution",
    }));
    all.extend(fields!(KinematicTarget {
        pose => "kinematic_target",
        active => "inactive_target",
    }));
    all.extend(fields!(ShapeRef {
        table_kind => "shape_ref",
        ordinal => "shape_ref",
    }));
    all.extend(fields!(GravityOf {
        acceleration => "gravity",
    }));
    let config = |_: PhysicsConfig| ();
    config(PhysicsConfig {
        dt: 0.,
        contact_hertz: 0.,
        contact_damping_ratio: 0.,
        slop: 0.,
        max_push_out_speed: 0.,
        restitution_threshold: 0.,
        linear_sleep_speed: 0.,
        angular_sleep_speed: 0.,
        substeps: 0,
        velocity_iterations: 0,
        relaxation_iterations: 0,
        quiet_ticks: 0,
    });
    all.push(("PhysicsConfig.*", "settings"));
    all.extend(fields!(Limits {
        max_bodies => "limits",
        max_colliders => "limits",
        max_active_pairs => "limits",
        max_manifolds => "limits",
        max_touching_pairs => "limits",
        max_joints => "limits",
        max_substeps => "limits",
        max_iterations => "limits",
        max_relaxation_iterations => "limits",
        max_constraint_rows => "limits",
        max_ccd_advances => "limits",
        max_impacts => "limits",
        max_scratch_bytes => "limits",
        max_entity_slots => "limits",
        max_map_row_slots => "limits",
        rebuild_keys_per_tick => "limits",
    }));
    all
}

/// Each list of the tiers' saved columns and settable resources, as physics
/// core declares it, by a type with a case for each: a column or resource the
/// list gains with no case in `shared_writer` or the tier's `tier_writer` does
/// not compile.
#[allow(dead_code)]
pub mod lists {
    macro_rules! kinds {
        ($list:ident, $saved:ident, [$($column:ident),*], [$($resource:ident),*]) => {
            pub mod $list {
                #[derive(Clone, Copy)]
                pub enum Kind {
                    $($column,)*
                    $($resource,)*
                }
                pub const ALL: &[(Kind, &str)] = &[
                    $((Kind::$column, stringify!($column)),)*
                    $((Kind::$resource, stringify!($resource)),)*
                ];
            }
        };
    }
    exact_game_physics_core::physics_lists!(kinds);
}

/// Which edit writes each column and resource both tiers register; `None` for
/// state only the step writes.
fn shared_writer(kind: lists::shared::Kind) -> Option<&'static str> {
    use lists::shared::Kind as K;
    match kind {
        K::Material => Some("collider_material"),
        K::ShapeRef => Some("shape_ref"),
        K::KinematicTarget => Some("kinematic_target"),
        K::PhysicsConfig => Some("settings"),
        K::Limits => Some("limits"),
        K::RebuildState | K::SolverDiagnostics | K::PublishedContacts => None,
        K::Impacts | K::TouchingSet | K::BaselineTouchingSet => None,
    }
}

/// Which edit writes each saved column and settable resource of the tier's
/// registration; `None` for state only the step writes. Physics core's lists
/// are matched by type; the lists other crates declare (the collider and pose
/// columns, the tier's shape table) are named here, and one the registration
/// gains with no entry fails the matrix by name.
fn writer(name: &str) -> Option<Option<&'static str>> {
    let shared = lists::shared::ALL.iter().find(|k| k.1 == name);
    if let Some(&(kind, _)) = shared {
        return Some(shared_writer(kind));
    }
    if let Some(&(kind, _)) = TIER_LIST.iter().find(|k| k.1 == name) {
        return Some(tier_writer(kind));
    }
    let edit = match untiered(name) {
        "Shapes" => "shape_table",
        "Collider" => "collider_shape",
        "Transform" => "transform",
        "Extent" | "Layers" | "Derived" => return Some(None),
        // The planar tier refuses a child collider (D1), so has no such edit.
        "Links" if !CHILDREN => return Some(None),
        "Links" => "child_collider",
        _ => return None,
    };
    Some(Some(edit))
}

/// The saved columns and resources of every list the tier registers.
fn registered() -> Vec<&'static str> {
    let registration = <Scene as Game>::registration();
    let mut names = Vec::new();
    for list in registration.lists() {
        let saved = list
            .columns
            .iter()
            .filter(|c| c.about.is_some())
            .map(|c| c.short);
        names.extend(saved);
        names.extend(list.resources.iter().map(|r| r.short));
    }
    names
}

fn untiered(name: &str) -> &str {
    name.strip_suffix("2D")
        .or_else(|| name.strip_suffix("3D"))
        .unwrap_or(name)
}

/// Where the save is taken relative to the edit and the step after it.
#[derive(Clone, Copy, Debug)]
enum SavePoint {
    BeforeEdit,
    BeforeStep,
    AfterStep,
}

/// One case: the uninterrupted world, a fork and a load taken at `at`, each
/// given the edit where it has not had it, agree for the next 120 ticks.
/// `seeded` loads a save with the owed record left out.
fn agree(
    name: &str,
    edit: fn(&mut World, &Fixture),
    asleep: bool,
    at: SavePoint,
    seeded: bool,
) -> bool {
    let mut live = scene();
    let fixture = live.edit(|w| {
        w.resource_mut::<PhysicsConfig>().quiet_ticks = if asleep { 2 } else { u16::MAX.into() };
        Fixture::new(w, name.ends_with("_target"))
    });
    live.step(4);
    let budget = exact_game_core::ForkBudget {
        ticks: TICKS,
        bytes: 1 << 16,
    };
    let taken = |live: &mut Sim| {
        let fork = live.fork(budget).unwrap();
        let (record, mut save) = (owed(live), live.save());
        if seeded && record != Owed::default() {
            save = without_owed(&save, &record);
        }
        (fork, Sim::load::<Scene>(&save).unwrap())
    };
    let (mut others, mut left) = match at {
        SavePoint::BeforeEdit => {
            let (mut fork, mut loaded) = taken(&mut live);
            for sim in [&mut live, &mut fork, &mut loaded] {
                sim.edit(|w| edit(w, &fixture));
            }
            ([fork, loaded], TICKS)
        }
        SavePoint::BeforeStep => {
            live.edit(|w| edit(w, &fixture));
            let (fork, loaded) = taken(&mut live);
            ([fork, loaded], TICKS)
        }
        SavePoint::AfterStep => {
            live.edit(|w| edit(w, &fixture));
            live.step(1);
            let (fork, loaded) = taken(&mut live);
            ([fork, loaded], TICKS)
        }
    };
    while left > 0 {
        live.step(1);
        for other in &mut others {
            other.step(1);
            if other.hash() != live.hash() || wake_set(other, &fixture) != wake_set(&live, &fixture)
            {
                return false;
            }
        }
        left -= 1;
    }
    true
}

/// Runs hourly, with the rest of this suite, in `game/scripts/check`.
#[test]
fn every_edit_continues_alike_from_every_save_point() {
    let mut edits = edits();
    edits.extend(motion_edits());
    let names: Vec<_> = edits.iter().map(|e| e.0).collect();
    let mut unwritten = Vec::new();
    for name in registered() {
        match writer(name) {
            Some(Some(edit)) => assert!(names.contains(&edit), "{name}: no edit `{edit}`"),
            Some(None) => {}
            None => unwritten.push(name),
        }
    }
    assert!(
        unwritten.is_empty(),
        "registered with no edit in the matrix: {unwritten:?}"
    );
    let mut cases = 0;
    let mut differ = Vec::new();
    for &(name, edit) in &edits {
        for asleep in [false, true] {
            for at in [
                SavePoint::BeforeEdit,
                SavePoint::BeforeStep,
                SavePoint::AfterStep,
            ] {
                cases += 1;
                if !agree(name, edit, asleep, at, false) {
                    differ.push(format!("{TIER}_{name}_{asleep}_{at:?}"));
                }
            }
        }
    }
    println!(
        "{TIER}: {cases} cases of {TICKS} ticks, {} differ",
        differ.len()
    );
    assert_eq!(cases, edits.len() * 6);
    assert_eq!(edits.len(), if CHILDREN { 34 } else { 33 });
    for (field, edit) in field_writers() {
        let reserved = edit == "none" && field.ends_with(".reserved");
        assert!(
            reserved || names.contains(&edit),
            "{field}: no edit `{edit}`"
        );
    }
    assert!(differ.is_empty(), "continuations differ: {differ:?}");
}

/// `n` sleeping circles far apart with no gravity, each pair joined, saved
/// after `edit` changes one body's mass.
fn sleepers(n: u32, edit: bool) -> (Sim, Vec<Entity>) {
    let mut sim = scene();
    let bodies = sim.edit(|w| {
        no_gravity(w);
        w.resource_mut::<PhysicsConfig>().quiet_ticks = 2;
        let bodies: Vec<_> = (0..n)
            .map(|i| {
                body(
                    w,
                    (i % 64) as f32 * 4.,
                    (i / 64) as f32 * 4.,
                    2,
                    circle(0.5),
                )
            })
            .collect();
        for pair in bodies.chunks(2) {
            let joint = w.spawn(());
            set(
                w,
                joint,
                Joint {
                    rest_length: 4.,
                    ..distance(pair[0], pair[1])
                },
            );
        }
        bodies
    });
    sim.step(4);
    if edit {
        sim.edit(|w| {
            let mut mass = *w.require::<Mass>(bodies[1]);
            mass.inv_mass = 0.25;
            set(w, bodies[1], mass);
        });
    }
    (sim, bodies)
}

/// What the first step after a load did: bodies gathered, active gathers,
/// stamp and slot entries initialised, joints visited.
fn first_step_work(save: &[u8]) -> [u64; 4] {
    let mut loaded = Sim::load::<Scene>(save).unwrap();
    let start = std::time::Instant::now();
    loaded.step(1);
    println!("{TIER} first step after a load: {:?}", start.elapsed());
    work(&mut loaded)
}

/// The cost law of the record (W10): the first step after a load does work in
/// proportion to what is owed, in every structure it touches. One owed edit of
/// a body joined to one other: two bodies gathered, two gathers, no stamp or
/// slot entry initialised (the load sized them), one joint visited, at 64 and
/// 512 sleepers alike; nothing owed, nothing at all. The time beside the counts
/// is printed, not asserted.
fn owed_work_is_bounded(save: impl Fn(&Sim, &[Entity]) -> Vec<u8>) -> Result<(), String> {
    for n in [64, 512] {
        let (live, bodies) = sleepers(n, true);
        let counted = first_step_work(&save(&live, &bodies));
        println!("{TIER} {n} sleepers, one owed: {counted:?} (bodies, gathers, stamped, joints)");
        // A release build counts bodies only.
        let law = if cfg!(debug_assertions) {
            [2, 2, 0, 1]
        } else {
            [2, 0, 0, 0]
        };
        if counted != law {
            return Err(format!("{n} sleepers: {counted:?} for one owed edit"));
        }
        let (idle, _) = sleepers(n, false);
        let counted = first_step_work(&idle.save());
        if counted != [0; 4] {
            return Err(format!("{n} sleepers owing nothing: {counted:?}"));
        }
    }
    Ok(())
}

#[test]
fn first_step_after_a_load_reads_what_is_owed() {
    owed_work_is_bounded(|live, _| live.save()).unwrap();
}

/// The save of `live` with its owed record replaced by `record`.
fn replaced(live: &Sim, record: &Owed) -> Vec<u8> {
    let mut sim = Sim::load::<Scene>(&live.save()).unwrap();
    let owed = owed(&mut sim);
    let save = without_owed(&sim.save(), &owed);
    let mut with = exact_game_core::data::Writer::new();
    with.len(1);
    with.str(CAPABILITY);
    with.bytes(&exact_game_core::data::encode(record));
    let mut none = exact_game_core::data::Writer::new();
    none.len(0);
    let none = none.into_bytes();
    [&save[..save.len() - none.len()], &with.into_bytes()[..]].concat()
}

#[test]
fn seeded_record_naming_every_body_breaks_the_cost_law() {
    // The save's record names every body: a step that gathers every row.
    let every = |live: &Sim, bodies: &[Entity]| {
        let edited = bodies.iter().map(|e| e.index).collect();
        replaced(
            live,
            &Owed {
                edited,
                ..Owed::default()
            },
        )
    };
    let refused = owed_work_is_bounded(every).unwrap_err();
    assert!(refused.contains("64 sleepers"), "{refused}");
}

#[test]
fn seeded_rebuild_that_gathers_nothing_breaks_the_cost_law() {
    // The save's record owes a fresh rebuild: a step that wakes and gathers
    // nothing, and initialises every slot and visits every joint.
    let fresh = |live: &Sim, _: &[Entity]| {
        replaced(
            live,
            &Owed {
                fresh: true,
                ..Owed::default()
            },
        )
    };
    let refused = owed_work_is_bounded(fresh).unwrap_err();
    assert!(refused.contains("64 sleepers: [0, 0, "), "{refused}");
}

/// A checkpoint of an empty record is zero-sized, so allocates nothing, and
/// costs nothing; one of a nonempty record costs the bytes it retains.
#[test]
fn an_empty_record_checkpoints_as_nothing() {
    use exact_game_core::Cost;
    for edit in [false, true] {
        let (mut sim, _) = sleepers(8, edit);
        sim.edit(|w| {
            let tier = capability(w);
            let checkpoint = tier.checkpoint();
            let owed = owed_of(w);
            let retained = std::mem::size_of::<Owed>() + 4 * owed.edited.len();
            let (size, cost) = match edit {
                false => (0, 0),
                true => (std::mem::size_of::<Owed>(), retained as u64),
            };
            assert_eq!(std::mem::size_of_val(&*checkpoint), size, "edited: {edit}");
            assert_eq!(tier.checkpoint_cost(), Cost::Bytes(cost), "edited: {edit}");
        });
    }
}

/// A step that refuses an edit leaves the save as it was, the owed record
/// among it, whatever else is owed; once repaired, the step matches a load.
#[test]
fn a_refused_edit_leaves_the_save_unchanged() {
    for (name, edit) in edits() {
        let mut live = scene();
        let fixture = live.edit(|w| {
            w.resource_mut::<PhysicsConfig>().quiet_ticks = 2;
            Fixture::new(w, name.ends_with("_target"))
        });
        live.step(4);
        live.edit(|w| {
            edit(w, &fixture);
            let refused = w.spawn(());
            set(w, refused, distance(fixture.bob, fixture.bob));
        });
        let before = live.save();
        let refused = live.edit(step).unwrap_err();
        assert_eq!(refused, StepError::Invalid("pair endpoints"), "{name}");
        assert_eq!(
            live.save(),
            before,
            "{name}: a refused step changed the save"
        );
        let mut loaded = Sim::load::<Scene>(&before).unwrap();
        let repair = |w: &mut World| {
            let mut refused = None;
            w.query::<&Joint>().for_each_entity(|e, j| {
                if j.endpoints[0] == j.endpoints[1] {
                    refused = Some(e);
                }
            });
            w.despawn(refused.unwrap());
        };
        live.edit(repair);
        loaded.edit(repair);
        live.step(1);
        loaded.step(1);
        assert_eq!(
            live.hash(),
            loaded.hash(),
            "{name}: repaired step after a refusal"
        );
    }
}

#[test]
fn seeded_matrix_without_the_owed_record_diverges_on_each_owed_row() {
    let mut missed = Vec::new();
    for (name, edit) in edits() {
        for asleep in [false, true] {
            let state = if asleep { "asleep" } else { "awake" };
            let id = format!("{name}_{state}");
            let owed = OWED.contains(&id.as_str());
            if owed && agree(name, edit, asleep, SavePoint::BeforeStep, true) {
                missed.push(format!("{TIER}_{id}"));
            }
        }
    }
    assert!(
        missed.is_empty(),
        "the matrix misses a lost owed record: {missed:?}"
    );
}
