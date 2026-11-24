//! What `present` gathers (LLP 1183 §8): nothing when no scope is declared, and
//! for a scope the entities whose saved and derived rows were marked, merged from
//! lists already in order, with comparisons bounded by the rows changed.

use exact_game_core::math::{Pose, Quat, Vec3};
use exact_game_core::*;

#[cfg(debug_assertions)]
type Check = Result<(), String>;

/// An entity's number: the tick changes those below a count.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Id(pub u32);

/// A tint the tick changes.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Tone(pub u32);

/// A component placed on one high-index entity.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Sparse(pub u32);

/// Two resources for verifying positioned resource-user range lookup.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct ResA(pub u32);
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct ResB(pub u32);

/// What a scope over `Tone` draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shade(pub u32);

components! {
    saved: [Id, Tone, Sparse],
    looks: [Shade],
    resources: [ResA, ResB],
}

/// `n` entities; the tick turns and retints those whose `Id` is below `k`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
pub struct Field {
    pub n: u32,
    pub k: u32,
}

/// The field with no scope declared.
struct Bare;

impl Game for Bare {
    type Args = Field;
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(w: &mut World, f: &Field) {
        for i in 0..f.n {
            let at = Pose {
                translation: Vec3::new(i as f32, 0.0, 0.0),
                ..Pose::IDENTITY
            };
            w.spawn((Transform(at), Id(i), Tone(0)));
        }
    }
    fn tick(w: &mut World, _: &Input, f: &Field) {
        let turn = Quat::from_axis_angle(Vec3::Y, 0.01);
        w.query::<(&Id, &mut Tone, &mut Transform)>()
            .for_each(|(id, mut tone, mut t)| {
                if id.0 < f.k {
                    tone.0 += 1;
                    t.0.rotation = turn * t.0.rotation;
                }
            });
    }
}

/// The field with one scope, over `Tone`.
#[cfg(debug_assertions)]
struct Scoped;

#[cfg(debug_assertions)]
impl Game for Scoped {
    type Args = Field;
    fn registration() -> Registration {
        Bare::registration()
    }
    fn setup(w: &mut World, f: &Field) {
        Bare::setup(w, f);
    }
    fn tick(w: &mut World, input: &Input, f: &Field) {
        Bare::tick(w, input, f);
    }
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Tone>(w, |_, tone, out| {
            out.look(Shade(tone.0));
        });
    }
}

/// One tick and its present, counted after two that settle the field.
#[cfg(debug_assertions)]
fn counted<G: Game<Args = Field>>(field: Field, fault: Option<PresentFault>) -> PresentWork {
    let mut sim = Sim::new::<G>(field, 1, Identity::default()).unwrap();
    #[cfg(debug_assertions)]
    fault.into_iter().for_each(|f| sim.inject_present(f));
    #[cfg(not(debug_assertions))]
    let _ = fault;
    sim.advance(2, &Settings::default());
    sim.step(1);
    sim.reset_counters();
    sim.present(&Settings::default());
    sim.present_work()
}

/// The laws, stated before the run, at two sizes of world eightfold apart:
/// with no scope, nothing gathered and nothing compared, though every entity
/// moved; with one scope over `Tone`, which `k` entities changed with their
/// transforms (so three columns are marked for each: `Tone`, `Transform` and
/// `WorldPose`), `k` entities gathered and at most `4 k` comparisons, two merges
/// of two lists of `k`.
#[cfg(debug_assertions)]
fn gathered(fault: Option<PresentFault>) -> Check {
    if !Counters::COUNTED {
        return Ok(());
    }
    let k = 500u32;
    for n in [8_000u32, 64_000] {
        let work = counted::<Bare>(Field { n, k: n }, fault);
        if work != PresentWork::default() {
            return Err(format!(
                "N = {n}, no scope: {} entities gathered and {} comparisons",
                work.gathered, work.comparisons
            ));
        }
        let work = counted::<Scoped>(Field { n, k }, fault);
        if work.gathered != k as u64 || work.comparisons > 4 * k as u64 {
            return Err(format!(
                "N = {n}, one scope: {} entities gathered and {} comparisons; the law is {k} \
                 and at most {}",
                work.gathered,
                work.comparisons,
                4 * k
            ));
        }
    }
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
fn present_gathers_nothing_with_no_scope_and_the_changed_rows_with_one() {
    gathered(None).unwrap();
}

#[cfg(debug_assertions)]
#[track_caller]
fn refused(check: Check, why: &str) {
    let found = check.expect_err("the check passed a seeded failure");
    assert!(
        found.contains(why),
        "refused, but not because {why:?}: {found}"
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_present_that_gathers_with_no_scope_is_refused() {
    refused(
        gathered(Some(PresentFault::GatherUnscoped)),
        "N = 8000, no scope: 8000 entities gathered",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_gather_that_sorts_is_refused() {
    refused(
        gathered(Some(PresentFault::GatherBySort)),
        "N = 8000, one scope: 500 entities gathered and",
    );
}

/// Five hundred scoped entities beside unrelated movers; only ten members move.
struct Disjoint;
impl Game for Disjoint {
    type Args = Field;
    fn registration() -> Registration {
        Bare::registration()
    }
    fn setup(w: &mut World, f: &Field) {
        for _ in 0..f.n {
            w.spawn(Transform(Pose::IDENTITY));
        }
        for i in 0..500 {
            w.spawn((Tone(i), Transform(Pose::IDENTITY)));
        }
    }
    fn tick(w: &mut World, _: &Input, _: &Field) {
        w.query::<&mut Transform>()
            .without::<Tone>()
            .for_each(|mut t| t.0.translation.x += 1.0);
        w.query::<(&Tone, &mut Transform)>()
            .for_each(|(tone, mut t)| {
                if tone.0 < 10 {
                    t.0.translation.x += 1.0;
                }
            });
    }
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Tone>(w, |e, _, out| {
            out.look(Shade(w.require::<WorldPose>(e).0.translation.x as u32));
        });
    }
}

/// The law, stated before the run: one scope of 500 members among 8,000 and
/// 64,000 unrelated movers, ten members changed, hands ten entities to the scope;
/// the marks, rows, members and pages it visits are at most 2,560 at both sizes,
/// five times the rows of a page its members are on, whatever the world's size.
#[cfg(debug_assertions)]
fn scoped_members(fault: Option<PresentFault>, walk: bool) -> Check {
    for n in [8_000, 64_000] {
        let mut sim = Sim::new::<Disjoint>(Field { n, k: 10 }, 1, Identity::default()).unwrap();
        fault.into_iter().for_each(|f| sim.inject_present(f));
        if walk {
            sim.seed_present(PresentSeed::WalkEveryMark);
        }
        sim.advance(2, &Settings::default());
        sim.step(1);
        sim.reset_counters();
        sim.present(&Settings::default());
        let work = sim.present_work();
        println!("unrelated={n}, members=500, changed=10: {work:?}");
        if work.gathered != 10 {
            return Err(format!(
                "unrelated={n}: {} entities handed to a scope; expected 10",
                work.gathered
            ));
        }
        let total = work.visited
            + work.copied
            + work.comparisons
            + work.membership
            + work.page_probes
            + work.row_probes;
        if total > 2_560 || work.allocated > 8 * 500 + 64 {
            return Err(format!(
                "unrelated={n}: work {total}/2560, allocated {}/4064",
                work.allocated
            ));
        }
    }
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
fn a_scope_gathers_only_its_changed_members_among_unrelated_movers() {
    scoped_members(None, false).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_gathering_unrelated_movers_is_refused() {
    refused(
        scoped_members(Some(PresentFault::GatherUnrelated), false),
        "entities handed to a scope",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_walking_every_mark_for_few_members_is_refused() {
    refused(scoped_members(None, true), "unrelated=8000: work");
}

/// Five hundred members beside unrelated movers; ten members move, and the scope
/// reads each member's `Sparse` row, which only edits give.
#[cfg(debug_assertions)]
struct Churn;
#[cfg(debug_assertions)]
impl Game for Churn {
    type Args = Field;
    fn registration() -> Registration {
        Bare::registration()
    }
    fn setup(w: &mut World, f: &Field) {
        Disjoint::setup(w, f);
    }
    fn tick(w: &mut World, input: &Input, f: &Field) {
        Disjoint::tick(w, input, f);
    }
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Tone>(w, |e, _, out| {
            let x = w.require::<Transform>(e).0.translation.x as u32;
            let sparse = w.get::<Sparse>(e).map_or(0, |s| s.0);
            out.look(Shade(x + 1_000 * sparse));
        });
    }
}

/// Each member's look and its value before, and the change log, of one present.
#[cfg(debug_assertions)]
type Published = (
    Vec<(Option<Shade>, Option<Shade>)>,
    Vec<(Owner, u64, Change)>,
);

/// The churned field's present after a tick and edits: a member added, one
/// removed, one written and written back to its value, one given a `Sparse`
/// row it read as absent, and ten moved.
#[cfg(debug_assertions)]
fn churned(n: u32, seeds: &[PresentSeed]) -> (Published, PresentWork) {
    let mut sim = Sim::new::<Churn>(Field { n, k: 10 }, 1, Identity::default()).unwrap();
    seeds.iter().for_each(|seed| sim.seed_present(*seed));
    sim.advance(2, &Settings::default());
    let mut members: Vec<Entity> = sim
        .world()
        .query::<&Tone>()
        .iter()
        .map(|(e, _)| e)
        .collect();
    let added = sim.edit(|w| {
        w.remove::<Tone>(members[100]);
        w.require_mut::<Transform>(members[200]).0.translation.x += 1.0;
        w.require_mut::<Transform>(members[200]).0.translation.x -= 1.0;
        w.insert(members[300], Sparse(1));
        w.spawn((Tone(500), Transform(Pose::IDENTITY)))
    });
    members.push(added);
    sim.step(1);
    let serial = sim.looks().serial();
    sim.reset_counters();
    sim.present(&Settings::default());
    let looks = sim.looks();
    let rows = members
        .iter()
        .map(|e| (looks.get(*e).copied(), looks.before(*e).copied()));
    let log = looks
        .changes(serial)
        .map(|c| (c.owner().clone(), c.look(), c.change()));
    ((rows.collect(), log.collect()), sim.present_work())
}

/// The law: the members' path publishes what the walk of every mark publishes,
/// looks, values before and change log alike; the ten movers read `Shade(3)`,
/// `Shade(2)` before; and the members' path visits under a quarter of the walk's.
#[cfg(debug_assertions)]
fn members_answer(seed: Option<PresentSeed>) -> Check {
    for n in [8_000, 64_000] {
        let (ordinary, work) = churned(n, seed.as_slice());
        let (walked, every) = churned(n, &[PresentSeed::WalkEveryMark]);
        if ordinary != walked {
            let differ = ordinary
                .0
                .iter()
                .zip(&walked.0)
                .filter(|(a, b)| a != b)
                .count();
            return Err(format!(
                "unrelated={n}: the members' path differs from the walk of every mark \
                 ({differ} members' looks, logs of {} and {})",
                ordinary.1.len(),
                walked.1.len()
            ));
        }
        let movers = &ordinary.0[..10];
        if movers
            .iter()
            .any(|row| *row != (Some(Shade(3)), Some(Shade(2))))
        {
            return Err(format!("unrelated={n}: the movers read {movers:?}"));
        }
        if work.visited * 4 >= every.visited {
            return Err(format!(
                "unrelated={n}: the members' path visited {}, the walk {}",
                work.visited, every.visited
            ));
        }
    }
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
fn a_scope_of_few_members_publishes_what_the_walk_of_every_mark_does() {
    members_answer(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_the_wrong_members_tested_is_refused() {
    refused(
        members_answer(Some(PresentSeed::WrongMembers)),
        "the members' path differs from the walk of every mark",
    );
}

#[test]
fn scopes_remove_departures_and_admit_reused_indexes_in_entity_order() {
    let mut sim = Sim::new::<Disjoint>(Field { n: 8000, k: 10 }, 1, Identity::default()).unwrap();
    let settings = Settings::default();
    sim.present(&settings);
    let members: Vec<_> = sim
        .world()
        .query::<&Tone>()
        .iter()
        .map(|(e, _)| e)
        .collect();
    sim.edit(|w| {
        w.remove::<Tone>(members[40]);
        w.despawn(members[41]);
        let reused = w.spawn((Tone(41), Transform(Pose::IDENTITY)));
        assert_eq!(reused.index, members[41].index);
        assert_ne!(reused.generation, members[41].generation);
    });
    sim.reset_counters();
    let report = sim.present(&settings);
    assert_eq!(report.scopes_rerun, 1);
    assert!(sim.looks().get::<Shade>(members[40]).is_none());
    assert!(sim.looks().get::<Shade>(members[41]).is_none());
    #[cfg(debug_assertions)]
    assert_eq!(sim.present_work().gathered, 2);
}

/// The comparison's cadence: three medians of 300 presents after 100 warmups.
#[test]
#[ignore = "release timing, run separately from acceptance"]
fn present_among_unrelated_movers_timing() {
    use std::time::Instant;
    let mut pooled = Vec::new();
    for _ in 0..3 {
        let mut sim =
            Sim::new::<Disjoint>(Field { n: 64_000, k: 10 }, 1, Identity::default()).unwrap();
        sim.advance(100, &Settings::default());
        let mut samples = Vec::new();
        for _ in 0..300 {
            sim.step(1);
            let start = Instant::now();
            let report = sim.present(&Settings::default());
            samples.push(start.elapsed().as_nanos());
            assert_eq!(report.scopes_rerun, 10);
        }
        samples.sort_unstable();
        println!(
            "500 scope members, 64000 unrelated movers, 10 changed members: {} ns",
            samples[150]
        );
        pooled.extend(samples);
    }
    pooled.sort_unstable();
    println!("pooled present median: {} ns", pooled[450]);
}

#[cfg(debug_assertions)]
struct HighScope;
#[cfg(debug_assertions)]
impl Game for HighScope {
    type Args = u32;
    fn registration() -> Registration {
        Bare::registration()
    }
    fn setup(w: &mut World, n: &u32) {
        let mut last = None;
        for i in 0..*n {
            last = Some(w.spawn(Id(i)));
        }
        w.insert(last.unwrap(), Sparse(0));
    }
    fn tick(_: &mut World, _: &Input, _: &u32) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Sparse>(w, |_, s, out| {
            out.look(Shade(s.0));
        });
    }
}

#[cfg(debug_assertions)]
fn high_scope_law(n: u32, fault: Option<PresentFault>) -> Check {
    let mut sim = Sim::new::<HighScope>(n, 1, Identity::default()).unwrap();
    fault.into_iter().for_each(|f| sim.inject_present(f));
    sim.present(&Settings::default());
    sim.edit(|w| w.query::<&mut Sparse>().for_each(|mut s| s.0 += 1));
    sim.reset_counters();
    sim.present(&Settings::default());
    let work = sim.present_work();
    let bound = 8;
    if work.scope_slots > bound {
        return Err(format!(
            "N = {n}: present scope touched {} slots; bound is {bound}",
            work.scope_slots
        ));
    }
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
fn single_high_index_scope_ignores_the_world_size() {
    for n in [1_000u32, 64_000] {
        high_scope_law(n, None).unwrap();
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_dense_present_scopes_are_refused() {
    for n in [1_000u32, 64_000] {
        refused(
            high_scope_law(n, Some(PresentFault::DenseScopes)),
            "present scope touched",
        );
    }
}

#[cfg(debug_assertions)]
struct ResourceRange;
#[cfg(debug_assertions)]
impl Game for ResourceRange {
    type Args = u32;
    fn registration() -> Registration {
        Bare::registration()
    }
    fn setup(w: &mut World, n: &u32) {
        w.insert_resource(ResA(0));
        w.insert_resource(ResB(0));
        for i in 0..=*n {
            w.spawn(Id(i));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &u32) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        let a_is_low = ResA::ID < ResB::ID;
        p.each::<Id>(w, |_, id, out| {
            let value = if id.0 == 0 {
                if a_is_low {
                    out.resource::<ResB>(w).0
                } else {
                    out.resource::<ResA>(w).0
                }
            } else if a_is_low {
                out.resource::<ResA>(w).0
            } else {
                out.resource::<ResB>(w).0
            };
            out.look(Shade(value));
        });
    }
}

#[cfg(debug_assertions)]
fn resource_user_range_law(n: u32, fault: Option<PresentFault>) -> Check {
    let mut sim = Sim::new::<ResourceRange>(n, 1, Identity::default()).unwrap();
    fault.into_iter().for_each(|f| sim.inject_present(f));
    sim.present(&Settings::default());
    let a_is_low = ResA::ID < ResB::ID;
    sim.edit(|w| {
        if a_is_low {
            w.resource_mut::<ResB>().0 += 1;
        } else {
            w.resource_mut::<ResA>().0 += 1;
        }
    });
    sim.reset_counters();
    let report = sim.present(&Settings::default());
    assert_eq!(report.scopes_rerun, 1);
    let work = sim.present_work();
    let bound = 2 * (u32::BITS - (n + 1).leading_zeros()) as u64 + 4;
    if work.user_steps > bound {
        return Err(format!(
            "N = {n}: resource user lookup took {} steps; bound is {bound}",
            work.user_steps
        ));
    }
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
fn resource_user_range_descends_once_at_both_sizes() {
    for n in [1_000u32, 64_000] {
        resource_user_range_law(n, None).unwrap();
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_scanning_resource_users_is_refused() {
    for n in [1_000u32, 64_000] {
        refused(
            resource_user_range_law(n, Some(PresentFault::ScanResourceUsers)),
            "resource user lookup took",
        );
    }
}
