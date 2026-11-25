use exact_game_core::{
    data::{migrate, LoadReport},
    *,
};
const OLD: Identity = Identity {
    logic: 71,
    content: 12,
};
const NOW: Identity = Identity {
    logic: 72,
    content: 12,
};
#[derive(Clone, Copy, Data)]
struct A(u32);
#[derive(Clone, Copy, Data)]
struct B(u32);
#[derive(Clone, Copy, Data)]
struct C(u32);
#[derive(Clone, Copy, Data)]
struct D(u32);
components! { saved: [A, B, C, D] }
mod earlier {
    use super::*;
    #[derive(Clone, Copy, Data)]
    #[data(name = "migration.Hull")]
    pub struct Hull {
        pub health: u8,
    }
    components! { saved: [Hull] }
    pub struct Game;
    impl exact_game_core::Game for Game {
        type Args = u32;
        fn registration() -> Registration {
            Registration::new().list(super::list()).list(list())
        }
        fn setup(w: &mut World, n: &u32) {
            for i in 0..*n {
                w.spawn((
                    Hull {
                        health: (i % 8) as u8,
                    },
                    A(i),
                    B(i),
                    C(i),
                    D(i),
                ));
            }
        }
        fn tick(_: &mut World, _: &Input, _: &u32) {}
        fn present(_: &Read, _: &mut Present, _: &Settings) {}
        fn view(_: &Read, _: &mut ViewTick) {}
    }
}
mod current {
    use super::*;
    #[derive(Clone, Copy, Data)]
    #[data(name = "migration.Hull")]
    pub struct Hull {
        pub health: u32,
    }
    components! { saved: [Hull] }
    pub struct Current<const FAULT: u8, const REMOVE: bool>;
    impl<const F: u8, const R: bool> Game for Current<F, R> {
        type Args = u32;
        fn registration() -> Registration {
            let r = Registration::new()
                .list(super::list())
                .list(list())
                .continues(
                    NOW,
                    OLD,
                    vec![migrate::<earlier::Hull, Hull>(|old| {
                        if R && old.health % 2 == 0 {
                            None
                        } else {
                            Some(Hull {
                                health: old.health as u32 * 10,
                            })
                        }
                    })],
                );
            #[cfg(debug_assertions)]
            let r = if F == 0 {
                r
            } else {
                use data::MigrationFault::*;
                r.migration_seeded([AllColumns, AfterDecode, SkipEvolved, KeepRuns][F as usize - 1])
            };
            r
        }
        fn setup(_: &mut World, _: &u32) {}
        fn tick(_: &mut World, _: &Input, _: &u32) {}
        fn present(_: &Read, _: &mut Present, _: &Settings) {}
        fn view(_: &Read, _: &mut ViewTick) {}
    }
}
use current::{Current, Hull};
fn save(n: u32) -> Vec<u8> {
    Sim::new::<earlier::Game>(n, 4, OLD).unwrap().save()
}
fn accept<const F: u8, const R: bool>(n: u32) -> Result<LoadReport, String> {
    let (sim, report) = Sim::load_reported::<Current<F, R>>(&save(n)).map_err(|e| e.to_string())?;
    let rows: Vec<_> = sim
        .world()
        .query::<&Hull>()
        .iter()
        .map(|(e, h)| (e.index, h.health))
        .collect();
    let want: Vec<_> = (0..n)
        .filter(|i| !R || i % 2 == 1)
        .map(|i| (i, i % 8 * 10))
        .collect();
    if rows != want {
        return Err("migration did not preserve row identities and values".into());
    }
    if Sim::identity_of(&sim.save()).unwrap() != NOW {
        return Err("build identity missing".into());
    }
    let (_, again) = Sim::load_reported::<Current<F, R>>(&sim.save()).map_err(|e| e.to_string())?;
    if again.records.iter().any(|r| r.migrated != 0) {
        return Err("step repeated".into());
    }
    Ok(report)
}
#[test]
fn retyping_precedes_the_build_decoder() {
    accept::<0, false>(8).unwrap();
}
#[test]
fn removed_rows_rewrite_runs() {
    assert_eq!(
        accept::<0, true>(8)
            .unwrap()
            .records
            .iter()
            .find(|r| r.id == Hull::ID)
            .unwrap()
            .removed,
        4
    );
}
#[cfg(debug_assertions)]
fn count_bound(report: &LoadReport, n: u64) -> Result<(), &'static str> {
    // Bound fixed before the reading: exactly N visited and migrated Hull rows;
    // no visits to the four retained columns, at N=1,000 and N=8,000.
    let h = report.records.iter().find(|r| r.id == Hull::ID).unwrap();
    if (h.migrated, h.visited) != (n, n) {
        return Err("changed-column work differs from N");
    }
    for id in [A::ID, B::ID, C::ID, D::ID] {
        if report.records.iter().any(|r| r.id == id && r.visited != 0) {
            return Err("retained column passed through migration");
        }
    }
    Ok(())
}
#[test]
#[cfg(debug_assertions)]
fn counts_are_only_the_changed_column() {
    for n in [1_000, 8_000] {
        let report = accept::<0, false>(n).unwrap();
        count_bound(&report, n as u64).unwrap();
        eprintln!("entities={n} migrated={n} visited={n} retained=0");
        assert!(count_bound(&accept::<1, false>(n).unwrap(), n as u64).is_err());
    }
}
#[test]
#[cfg(debug_assertions)]
fn seeded_decode_before_step_is_refused() {
    assert!(accept::<2, false>(8).is_err());
}
#[test]
#[cfg(debug_assertions)]
fn seeded_removed_row_keeps_run_is_refused() {
    assert!(accept::<4, true>(8).is_err());
}

struct Units<const SEED: bool>;
impl<const S: bool> Game for Units<S> {
    type Args = u32;
    fn registration() -> Registration {
        let r = earlier::Game::registration().continues(
            NOW,
            OLD,
            vec![migrate::<A, A>(|A(v)| Some(A(v + 1)))],
        );
        #[cfg(debug_assertions)]
        let r = if S {
            r.migration_seeded(data::MigrationFault::SkipEvolved)
        } else {
            r
        };
        r
    }
    fn setup(_: &mut World, _: &u32) {}
    fn tick(_: &mut World, _: &Input, _: &u32) {}
    fn present(_: &Read, _: &mut Present, _: &Settings) {}
    fn view(_: &Read, _: &mut ViewTick) {}
}
fn units<const S: bool>() -> bool {
    let sim = Sim::load::<Units<S>>(&save(8)).unwrap();
    let ok = sim
        .world()
        .query::<&A>()
        .iter()
        .all(|(e, a)| a.0 == e.index + 1);
    ok
}
#[test]
fn identity_selects_a_step_even_when_the_shape_evolves() {
    assert!(units::<false>());
}
#[test]
#[cfg(debug_assertions)]
fn seeded_skip_evolved_is_refused() {
    assert!(!units::<true>());
}

#[test]
fn unlisted_identity_still_refuses_a_retyped_shape() {
    let old = Sim::new::<earlier::Game>(1, 4, Identity::default())
        .unwrap()
        .save();
    assert!(Sim::load::<Current<0, false>>(&old).is_err());
    assert!(Current::<0, false>::registration().accepts_identity(OLD, NOW));
    assert!(!Current::<0, false>::registration().accepts_identity(OLD, Identity::default()));
}

#[test]
fn kept_save_check_refuses_missing_fixture_report_and_hash() {
    use data::{FieldChange, RecordChange};
    use exact_game_save_check::{check, Fixture};
    let bytes = save(8);
    let mut expected = Sim::new::<Current<0, false>>(8, 4, NOW).unwrap();
    expected.edit(|w| {
        for i in 0..8 {
            w.spawn((Hull { health: i * 10 }, A(i), B(i), C(i), D(i)));
        }
    });
    let data::Shape::Record(shape) = Hull::shape() else {
        unreachable!()
    };
    let report = LoadReport {
        records: vec![
            RecordChange {
                id: 0,
                #[cfg(debug_assertions)]
                visited: 1,
                ..Default::default()
            },
            RecordChange {
                id: Hull::ID,
                migrated: 8,
                changed: 8,
                #[cfg(debug_assertions)]
                visited: 8,
                ..Default::default()
            },
        ],
        fields: vec![FieldChange {
            id: Hull::ID,
            tag: shape.fields[0].tag,
            changed: 8,
            ..Default::default()
        }],
    };
    let fixture = Fixture {
        save: &bytes,
        report,
        drive: |_| {},
        hash: expected.hash(),
    };
    check::<Current<0, false>>(std::slice::from_ref(&fixture), None).unwrap();
    assert!(check::<Current<0, false>>(&[], None)
        .unwrap_err()
        .contains("no kept save"));
    let mut wrong = fixture.clone();
    wrong.report.fields.clear();
    assert!(check::<Current<0, false>>(&[wrong], None)
        .unwrap_err()
        .contains("load report differs"));
    let mut wrong = fixture;
    wrong.hash ^= 1;
    assert!(check::<Current<0, false>>(&[wrong], None)
        .unwrap_err()
        .contains("continued hash"));
}

mod evolved {
    use super::*;
    #[derive(Clone, Copy, Data)]
    #[data(name = "migration.Hull")]
    pub struct Hull {
        pub health: u8,
        #[data(default)]
        pub shield: u32,
    }
    components! { saved: [Hull] }
    pub struct Build;
    impl Game for Build {
        type Args = u32;
        fn registration() -> Registration {
            Registration::new().list(super::list()).list(list())
        }
        fn setup(_: &mut World, _: &u32) {}
        fn tick(_: &mut World, _: &Input, _: &u32) {}
    }
}
#[test]
fn defaulted_fields_are_reported_without_a_step() {
    let (s, report) = Sim::load_reported::<evolved::Build>(&save(8)).unwrap();
    let r = report.records.iter().find(|r| r.id == Hull::ID).unwrap();
    assert_eq!((r.migrated, r.defaulted, r.removed), (0, 8, 0));
    let values: Vec<_> = s
        .world()
        .query::<&evolved::Hull>()
        .iter()
        .map(|(_, h)| (h.health, h.shield))
        .collect();
    assert_eq!(values, (0..8).map(|i| (i, 0)).collect::<Vec<_>>());
    assert_eq!(
        report
            .fields
            .iter()
            .find(|f| f.id == Hull::ID)
            .unwrap()
            .defaulted,
        8
    );
}
mod same_bytes {
    use super::*;
    struct Build;
    impl Game for Build {
        type Args = i32;
        fn registration() -> Registration {
            earlier::Game::registration().continues(
                NOW,
                OLD,
                vec![migrate::<u32, i32>(|v| Some(v as i32))],
            )
        }
        fn setup(_: &mut World, _: &i32) {}
        fn tick(_: &mut World, _: &Input, _: &i32) {}
    }
    #[test]
    fn changed_shape_counts_even_when_bytes_match() {
        let (_, report) = Sim::load_reported::<Build>(&save(8)).unwrap();
        let args = report.records.iter().find(|r| r.id == 0).unwrap();
        assert_eq!((args.migrated, args.changed), (1, 1));
    }
}
mod renamed {
    use super::*;
    #[derive(Clone, Copy, Data)]
    struct Armor {
        health: u8,
    }
    components! { saved: [Armor] }
    pub struct Build<const FAULT: u8 = 0>;
    impl<const F: u8> Game for Build<F> {
        type Args = u32;
        fn registration() -> Registration {
            let r = Registration::new()
                .list(super::list())
                .list(list())
                .continues(
                    NOW,
                    OLD,
                    vec![
                        data::renamed(earlier::Hull::ID, Armor::ID),
                        data::dropped(A::ID),
                    ],
                );
            #[cfg(debug_assertions)]
            let r = match F {
                1 => r.migration_seeded(data::MigrationFault::KeepDropped),
                2 => r.migration_seeded(data::MigrationFault::SkipRename),
                3 => r.migration_seeded(data::MigrationFault::AllColumns),
                _ => r,
            };
            r
        }
        fn setup(_: &mut World, _: &u32) {}
        fn tick(_: &mut World, _: &Input, _: &u32) {}
    }
    fn accepts<const F: u8>() -> bool {
        let bytes = save(8);
        let Ok((s, r)) = Sim::load_reported::<Build<F>>(&bytes) else {
            return false;
        };
        let Ok(plain) = Sim::load::<Build<F>>(&bytes) else {
            return false;
        };
        plain.save() == s.save()
            && s.world().query::<&Armor>().iter().count() == 8
            && s.world().query::<&A>().iter().count() == 0
            && s.world().query::<&B>().iter().count() == 8
            && r.records.iter().find(|r| r.id == A::ID).unwrap().removed == 8
    }
    #[test]
    #[cfg(debug_assertions)]
    fn header_only_steps_visit_no_rows_at_two_sizes() {
        // Bound fixed before reading: zero component-row visits for header-only
        // steps at 1,000 and 8,000 entities, including the retained columns.
        let bound =
            |report: &LoadReport| report.records.iter().all(|r| r.id == 0 || r.visited == 0);
        for n in [1_000, 8_000] {
            let bytes = save(n);
            let (sim, work) = Sim::load_migration_work::<Build<0>>(&bytes).unwrap();
            assert!(bound(&work), "header-only work: {work:?}");
            assert_eq!(sim.save(), Sim::load::<Build<0>>(&bytes).unwrap().save());
            let (_, seeded) = Sim::load_migration_work::<Build<3>>(&bytes).unwrap();
            assert!(!bound(&seeded));
            eprintln!("header-only entities={n} component_visits=0");
        }
    }
    #[test]
    fn declared_drop_and_rename_keep_the_other_rows() {
        assert!(accepts::<0>());
    }
    #[test]
    #[cfg(debug_assertions)]
    fn seeded_drop_is_refused() {
        assert!(!accepts::<1>());
    }
    #[test]
    #[cfg(debug_assertions)]
    fn seeded_rename_is_refused() {
        assert!(!accepts::<2>());
    }
}
