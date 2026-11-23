//! Scope work laws (LLP 1183.000 F1), with bounds fixed before implementation.

use exact_game_core::math::Pose;
use exact_game_core::*;

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Member;
#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Tint(u32);
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shade(u32);
components! { saved: [Member, Tint], looks: [Shade], }

struct Field;
impl Game for Field {
    type Args = u32;
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(w: &mut World, n: &u32) {
        for _ in 0..*n {
            w.spawn((Member, Tint(0), Transform(Pose::IDENTITY)));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &u32) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Member>(w, |e, _, out| {
            out.look(Shade(w.require::<Tint>(e).0));
        });
    }
}

#[cfg(debug_assertions)]
#[derive(Clone, Copy, Debug)]
enum Law {
    Unread,
    Rest,
    TenReads,
    InPlace,
}

#[cfg(debug_assertions)]
fn check(n: u32, law: Law, fault: Option<PresentFault>) -> Result<(), String> {
    let mut sim = Sim::new::<Field>(n, 1, Identity::default()).unwrap();
    let settings = Settings::default();
    sim.present(&settings);
    fault.into_iter().for_each(|f| sim.inject_present(f));
    sim.edit(|w| match law {
        Law::Unread => w
            .query::<&mut Transform>()
            .for_each(|mut t| t.0.translation.x += 1.0),
        Law::Rest => {}
        Law::TenReads | Law::InPlace => {
            for (_, mut tint) in w.query::<&mut Tint>().iter().take(10) {
                tint.0 += 1;
            }
        }
    });
    sim.reset_counters();
    let report = sim.present(&settings);
    let work = sim.present_work();
    println!("N={n}, {law:?}: {report:?}; {work:?}");
    let ok = match law {
        Law::Unread => {
            report.scopes_rerun == 0
                && sim.counters().look_rows_written() == 0
                && work.visited + work.watermarks + work.page_probes + work.row_probes <= 32
        }
        Law::Rest => {
            work.membership == 0
                && work.visited + work.watermarks + work.page_probes + work.row_probes <= 32
        }
        Law::TenReads => {
            report.scopes_rerun == 10
                && work.membership == 0
                && work.visited
                    + work.copied
                    + work.comparisons
                    + work.page_probes
                    + work.row_probes
                    <= 32 + 16 * 10 + u64::from(n).div_ceil(512) + 512 * 10
        }
        Law::InPlace => report.scopes_rerun == 10 && work.scope_slots <= 10,
    };
    if ok {
        Ok(())
    } else {
        Err(format!("N={n}: {law:?} exceeds its scope work bound"))
    }
}

// All three laws run through the same acceptance as their seeded excess work.
#[cfg(debug_assertions)]
const LAWS: &[Law] = &[Law::Unread, Law::Rest, Law::TenReads];

#[cfg(debug_assertions)]
#[test]
fn scope_read_laws_hold_at_both_sizes() {
    for &law in LAWS {
        for n in [8_000, 64_000] {
            check(n, law, None).unwrap();
        }
    }
}

#[cfg(debug_assertions)]
#[test]
fn ten_reruns_change_ten_scope_entries_in_place() {
    for n in [8_000, 64_000] {
        check(n, Law::InPlace, None).unwrap();
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_removing_and_reinserting_a_scope_is_refused() {
    for n in [8_000, 64_000] {
        let refusal = check(n, Law::InPlace, Some(PresentFault::ReinsertScope)).unwrap_err();
        assert!(refusal.contains("InPlace"));
        println!("{refusal}");
    }
}

struct EqualLooks;
impl Game for EqualLooks {
    type Args = u32;
    fn registration() -> Registration {
        Field::registration()
    }
    fn setup(w: &mut World, n: &u32) {
        Field::setup(w, n);
    }
    fn tick(_: &mut World, _: &Input, _: &u32) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Member>(w, |entity, _, out| {
            std::hint::black_box(w.require::<Tint>(entity).0);
            out.look(Shade(0));
        });
    }
}

#[test]
#[ignore = "release timing, run separately from acceptance"]
fn scope_timing_bars() {
    use std::time::Instant;
    let n = 64_000;
    let mut sim = Sim::new::<EqualLooks>(n, 1, Identity::default()).unwrap();
    let settings = Settings::default();
    sim.present(&settings);
    for cell in ["rerun", "rest", "unread"] {
        let mut samples = Vec::new();
        for i in 0..400 {
            sim.edit(|w| match cell {
                "rerun" => w.query::<&mut Tint>().for_each(|mut tint| tint.0 += 1),
                "unread" => w
                    .query::<&mut Transform>()
                    .for_each(|mut t| t.0.translation.x += 1.0),
                _ => {}
            });
            let started = Instant::now();
            std::hint::black_box(sim.present(&settings));
            if i >= 100 {
                samples.push(started.elapsed().as_nanos());
            }
        }
        samples.sort_unstable();
        let median = samples[samples.len() / 2];
        let bar = if cell == "rerun" {
            120 * u128::from(n)
        } else {
            2_000
        };
        println!(
            "N={n} cell={cell} median={median}ns per_scope={}ns bar={bar}ns {}",
            median / u128::from(n),
            if median < bar { "met" } else { "MISSED" }
        );
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_unread_marks_and_member_rebuild_are_refused() {
    for (law, fault) in [
        (Law::Unread, PresentFault::AnyOwnerMark),
        (Law::Unread, PresentFault::WalkUnread),
        (Law::Rest, PresentFault::RebuildMembers),
    ] {
        for n in [8_000, 64_000] {
            println!("{}", check(n, law, Some(fault)).unwrap_err());
        }
    }
}

#[cfg(debug_assertions)]
mod recording_laws {
    use super::*;
    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    struct Watch {
        target: Entity,
        whole: bool,
    }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    struct Branch(bool);
    #[derive(Clone, Copy, Default, Data)]
    struct Unused(u32);
    components! { saved: [Watch], resources: [Branch, Unused], }
    #[derive(Clone, Copy, Default, Data)]
    struct ReadersArgs {
        n: u32,
        whole: bool,
    }
    struct Readers;
    impl Game for Readers {
        type Args = ReadersArgs;
        fn registration() -> Registration {
            Field::registration().list(list())
        }
        fn setup(w: &mut World, &ReadersArgs { n, whole }: &Self::Args) {
            w.insert_resource(Branch(false));
            w.insert_resource(Unused(0));
            for _ in 0..n {
                let target = w.spawn(Tint(0));
                if !whole {
                    w.spawn(Watch { target, whole });
                }
            }
            if whole {
                let target = w.query::<&Tint>().iter().next().unwrap().0;
                w.spawn(Watch { target, whole });
            }
        }
        fn tick(_: &mut World, _: &Input, _: &Self::Args) {}
        fn present(w: &Read, p: &mut Present, _: &Settings) {
            p.each::<Watch>(w, |_, watch, out| {
                let value = if watch.whole {
                    w.query::<&Tint>().iter().map(|(_, t)| t.0).sum()
                } else {
                    w.require::<Tint>(watch.target).0
                };
                out.look(Shade(value));
            });
        }
    }
    #[cfg(debug_assertions)]
    fn other_reads(n: u32, whole: bool, fault: Option<PresentFault>) -> Result<(), String> {
        let mut sim =
            Sim::new::<Readers>(ReadersArgs { n, whole }, 1, Identity::default()).unwrap();
        fault.into_iter().for_each(|f| sim.inject_present(f));
        let settings = Settings::default();
        sim.present(&settings);
        sim.edit(|w| {
            for (_, mut v) in w
                .query::<&mut Tint>()
                .iter()
                .step_by(n as usize / 10)
                .take(if whole { 1 } else { 10 })
            {
                v.0 += 1;
            }
        });
        sim.reset_counters();
        let report = sim.present(&settings);
        let work = sim.present_work();
        let k = if whole { 1 } else { 10 };
        println!("other N={n} whole={whole}: {report:?}; {work:?}");
        let proof = sim.present_all(&settings);
        if report.scopes_rerun != k
            || work.visited
                + work.user_steps
                + work.copied
                + work.comparisons
                + work.page_probes
                + work.row_probes
                > 32 + 64 * k + (2 * u64::from(n)).div_ceil(512) + 512 * k
            || proof.is_err()
        {
            return Err(format!(
                "other reads N={n} whole={whole}: reruns={}, proof={proof:?}",
                report.scopes_rerun
            ));
        }
        Ok(())
    }
    #[cfg(debug_assertions)]
    #[test]
    fn other_entity_and_whole_column_work_follows_changed_reads() {
        for n in [8_000, 64_000] {
            for whole in [false, true] {
                other_reads(n, whole, None).unwrap();
                println!(
                    "{}",
                    other_reads(
                        n,
                        whole,
                        Some(if whole {
                            PresentFault::MissColumn
                        } else {
                            PresentFault::MissRow
                        })
                    )
                    .unwrap_err()
                );
            }
        }
    }
    #[cfg(debug_assertions)]
    #[test]
    fn membership_gain_loss_and_same_tick_reuse_change_only_their_scopes() {
        for n in [8_000, 64_000] {
            for seed in [false, true] {
                let mut sim = Sim::new::<Field>(n, 1, Identity::default()).unwrap();
                let settings = Settings::default();
                sim.present(&settings);
                if seed {
                    sim.inject_present(PresentFault::MissMembership);
                }
                let entities: Vec<_> = sim
                    .world()
                    .query::<&Member>()
                    .iter()
                    .take(2)
                    .map(|(e, _)| e)
                    .collect();
                let (gained, reused) = sim.edit(|w| {
                    let gained = w.spawn((Member, Tint(4)));
                    w.remove::<Member>(entities[0]);
                    w.despawn(entities[1]);
                    let reused = w.spawn((Member, Tint(7)));
                    (gained, reused)
                });
                assert_eq!(reused.index, entities[1].index);
                sim.reset_counters();
                let report = sim.present(&settings);
                let work = sim.present_work();
                println!("membership N={n}: {report:?}; {work:?}");
                let proof = sim.present_all(&settings);
                let accepted = (report.scopes_rerun, report.added, report.removed) == (2, 2, 2)
                    && work.gathered == 3
                    && work.visited
                        + work.copied
                        + work.comparisons
                        + work.page_probes
                        + work.row_probes
                        <= 80 + 2 * (u64::from(n) + 1).div_ceil(512) + 4 * 512
                    && proof.is_ok();
                assert_eq!(accepted, !seed);
                if seed {
                    println!("membership seed N={n}: {}", proof.unwrap_err());
                    continue;
                }
                assert_eq!(work.gathered, 3);
                assert!(
                    work.visited
                        + work.copied
                        + work.comparisons
                        + work.page_probes
                        + work.row_probes
                        <= 80 + 2 * (u64::from(n) + 1).div_ceil(512) + 4 * 512
                );
                assert_eq!(sim.looks().get::<Shade>(gained), Some(&Shade(4)));
                assert_eq!(sim.looks().get::<Shade>(reused), Some(&Shade(7)));
                assert!(sim.looks().get::<Shade>(entities[1]).is_none());
            }
        }
    }

    struct Switching;
    impl Game for Switching {
        type Args = u32;
        fn registration() -> Registration {
            Field::registration().list(list())
        }
        fn setup(w: &mut World, n: &u32) {
            Field::setup(w, n);
            w.insert_resource(Branch(false));
            w.insert_resource(Unused(0));
        }
        fn tick(_: &mut World, _: &Input, _: &u32) {}
        fn present(w: &Read, p: &mut Present, _: &Settings) {
            p.each::<Member>(w, |e, _, out| {
                let value = if w.resource::<Branch>().0 {
                    0
                } else {
                    w.require::<Tint>(e).0
                };
                out.look(Shade(value));
            });
            p.global(|out| {
                let value = if w.resource::<Branch>().0 {
                    0
                } else {
                    w.query::<&Tint>().iter().map(|(_, t)| t.0).sum()
                };
                out.instance("total").look(Shade(value));
            });
        }
    }
    #[cfg(debug_assertions)]
    #[test]
    fn changing_reads_prunes_own_and_global_column_unions() {
        for n in [8_000, 64_000] {
            let mut sim = Sim::new::<Switching>(n, 1, Identity::default()).unwrap();
            let settings = Settings::default();
            sim.present(&settings);
            assert_eq!(sim.present(&settings).scopes_rerun, 0);
            sim.edit(|w| w.resource_mut::<Branch>().0 = true);
            assert_eq!(sim.present(&settings).scopes_rerun, n as u64 + 1);
            sim.edit(|w| w.query::<&mut Tint>().for_each(|mut t| t.0 += 1));
            sim.reset_counters();
            assert_eq!(sim.present(&settings).scopes_rerun, 0);
            assert!(sim.present_work().visited <= 4);
            assert_eq!(sim.present_work().membership, 0);
            sim.present_all(&settings).unwrap();
        }
    }
    fn unread_resource(n: u32, fault: Option<PresentFault>) -> Result<(), String> {
        let mut sim = Sim::new::<Switching>(n, 1, Identity::default()).unwrap();
        let settings = Settings::default();
        sim.present(&settings);
        fault.into_iter().for_each(|f| sim.inject_present(f));
        sim.edit(|w| w.resource_mut::<Unused>().0 += 1);
        sim.reset_counters();
        let report = sim.present(&settings);
        let work = sim.present_work();
        println!("unread resource N={n}: {report:?}; {work:?}");
        if work.user_steps != 0 || report.scopes_rerun != 0 {
            return Err(format!(
                "unread resource searched {} reader steps",
                work.user_steps
            ));
        }
        Ok(())
    }
    #[test]
    fn unread_resource_marks_never_search_retained_readers() {
        for n in [8_000, 64_000] {
            unread_resource(n, None).unwrap();
        }
    }
    #[test]
    fn seeded_unread_resource_search_is_refused() {
        for n in [8_000, 64_000] {
            println!(
                "{}",
                unread_resource(n, Some(PresentFault::ScanResourceUsers)).unwrap_err()
            );
        }
    }
}
