//! Capacity (LLP 1188 D2, D7): a step over a resident or scratch capacity is
//! refused whole, naming the `Limits` field, what it required and the limit;
//! `Limits::sized` admits the scene its counts state; an impact past
//! `max_impacts` is reported, not refused.
use super::*;

/// Eight boxes in a row on a floor, two of them joined, and a swept ball
/// falling onto the floor; ten bodies, each touching at most nine others.
fn scene_with(limits: Limits) -> Sim {
    let mut sim = scene();
    sim.edit(|w| {
        *w.resource_mut::<Limits>() = limits;
        gravity(w);
        floor(w);
        let boxes: Vec<_> = (0..8)
            .map(|i| body(w, i as f32 * 1.5, 0.5, MotionKind::DYNAMIC, block(0.5, 0.5)))
            .collect();
        let joint = w.spawn(());
        let row = Joint {
            endpoints: [boxes[0], boxes[1]].map(EntityKey::from_entity),
            rest_length: 1.5,
            ..Default::default()
        };
        set(w, joint, row);
        let ball = body(w, -3., 2., MotionKind::DYNAMIC, circle(0.5));
        select_sweep(w, ball, true);
    });
    sim
}

#[test]
fn sized_limits_admit_the_scene_their_counts_state() {
    let mut sim = scene_with(Limits::sized(10, 9, 1));
    for tick in 0..90 {
        if let Err(error) = sim.edit(step) {
            panic!("tick {tick}: {error:?}");
        }
    }
    // The default limits admit no body: the first capacity a step charges,
    // the entity slots its first row needs, refuses it.
    let mut empty = scene_with(Limits::default());
    let before = empty.save();
    let refused = empty.edit(step);
    assert!(
        matches!(
            refused,
            Err(StepError::Capacity { field: "max_entity_slots", required, limit: 0 }) if required > 0
        ),
        "{refused:?}"
    );
    assert_eq!(empty.save(), before);
}

type Lower = fn(&mut Limits, &mut PhysicsConfig);

/// Each field a step can be refused by, lowered below the scene's need.
const LOWERED: [(&str, Lower); 13] = [
    ("max_bodies", |l, _| l.max_bodies = 1),
    ("max_colliders", |l, _| l.max_colliders = 1),
    ("max_active_pairs", |l, _| l.max_active_pairs = 1),
    ("max_manifolds", |l, _| l.max_manifolds = 1),
    ("max_touching_pairs", |l, _| l.max_touching_pairs = 1),
    ("max_joints", |l, _| l.max_joints = 0),
    ("max_substeps", |l, c| c.substeps = l.max_substeps + 1),
    ("max_iterations", |l, c| {
        c.velocity_iterations = l.max_iterations + 1
    }),
    ("max_relaxation_iterations", |l, c| {
        l.max_relaxation_iterations = 1;
        c.relaxation_iterations = 2;
    }),
    ("max_constraint_rows", |l, _| l.max_constraint_rows = 1),
    ("max_scratch_bytes", |l, _| l.max_scratch_bytes = 1),
    ("max_entity_slots", |l, _| l.max_entity_slots = 1),
    ("max_map_row_slots", |l, _| l.max_map_row_slots = 1),
];

#[test]
fn every_capacity_refusal_names_its_field_its_need_and_its_limit() {
    let mut failures = Vec::new();
    for (name, lower) in LOWERED {
        let mut sim = scene_with(Limits::sized(10, 9, 1));
        sim.step(1);
        let limit = sim.edit(|w| {
            let (mut l, mut c) = (*w.resource::<Limits>(), *w.resource::<PhysicsConfig>());
            lower(&mut l, &mut c);
            *w.resource_mut::<Limits>() = l;
            *w.resource_mut::<PhysicsConfig>() = c;
            l
        });
        let before = sim.save();
        match sim.edit(step) {
            Err(StepError::Capacity {
                field,
                required,
                limit: refused,
            }) if field == name && required > refused => {
                let fields = [
                    ("max_bodies", limit.max_bodies),
                    ("max_colliders", limit.max_colliders),
                    ("max_active_pairs", limit.max_active_pairs),
                    ("max_manifolds", limit.max_manifolds),
                    ("max_touching_pairs", limit.max_touching_pairs),
                    ("max_joints", limit.max_joints),
                    ("max_substeps", limit.max_substeps),
                    ("max_iterations", limit.max_iterations),
                    ("max_relaxation_iterations", limit.max_relaxation_iterations),
                    ("max_constraint_rows", limit.max_constraint_rows),
                    ("max_scratch_bytes", limit.max_scratch_bytes),
                    ("max_entity_slots", limit.max_entity_slots),
                    ("max_map_row_slots", limit.max_map_row_slots),
                ];
                let expected = fields.iter().find(|f| f.0 == name).unwrap().1;
                if refused != u64::from(expected) {
                    failures.push(format!("{name}: limit {refused}, field holds {expected}"));
                }
            }
            other => failures.push(format!("{name}: {other:?}")),
        }
        if sim.save() != before {
            failures.push(format!("{name}: the refused step wrote"));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// Swept balls landing in one tick: the impacts the step publishes.
fn landing(max_impacts: u32, fault: SupportFault) -> (Vec<Impact>, u64) {
    let mut sim = scene();
    sim.edit(|w| {
        arm(w, fault);
        w.resource_mut::<Limits>().max_impacts = max_impacts;
        gravity(w);
        floor(w);
        for i in 0..4 {
            let ball = body(w, i as f32 * 3., 2., MotionKind::DYNAMIC, circle(0.5));
            select_sweep(w, ball, true);
        }
    });
    for _ in 0..60 {
        sim.edit(step).unwrap();
        let over = tool_report(&mut sim).impacts_over_capacity;
        let impacts = sim.world().resource::<Impacts>().as_slice().to_vec();
        if !impacts.is_empty() || over != 0 {
            // What the step published is a save that decodes.
            Sim::load::<Scene>(&sim.save()).expect("the accepted save loads");
            return (impacts, over);
        }
    }
    panic!("no ball landed");
}

#[test]
fn impacts_past_capacity_are_reported_first_in_canonical_order() {
    let (all, over) = landing(64, SupportFault::None);
    assert_eq!((all.len(), over), (4, 0), "{all:?}");
    let (first, over) = landing(2, SupportFault::None);
    assert_eq!(over, 2);
    assert_eq!(first, all[..2]);
}

/// Seed: keeping the last impacts in canonical order instead of the first.
#[test]
fn keeping_the_last_impacts_is_refused() {
    let (all, _) = landing(64, SupportFault::None);
    let (kept, _) = landing(2, SupportFault::KeepLastImpacts);
    assert_ne!(kept, all[..2], "the seed keeps the first impacts");
}

/// `Limits::sized` counts candidates, not contacts: two balls whose bounds
/// overlap but which do not touch are one candidate pair. Stated as no
/// candidates, the step is refused by the field that counts them; stated as
/// one, it is admitted.
#[test]
fn sized_limits_admit_the_candidates_they_state() {
    let run = |contacts: u32| {
        let mut sim = scene();
        sim.edit(|w| {
            no_gravity(w);
            w.insert_resource(Limits::sized(2, contacts, 0));
            for (x, y) in [(0., 0.), (0.8, 0.8)] {
                body(w, x, y, MotionKind::DYNAMIC, circle(0.5));
            }
            step(w)
        })
    };
    match run(0) {
        Err(StepError::Capacity { field, .. }) => assert_eq!(field, "max_active_pairs"),
        other => panic!("{other:?}"),
    }
    assert!(run(1).is_ok(), "{:?}", run(1));
}
