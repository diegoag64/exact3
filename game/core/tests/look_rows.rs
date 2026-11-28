//! Row invalidation is bounded by changed readers at 8 and 64 rows.
#![cfg(debug_assertions)]
use exact_game_core::*;
use std::{
    panic::{catch_unwind, AssertUnwindSafe},
    rc::Rc,
};

#[derive(Clone, Copy, Data)]
struct Style {
    value: u32,
}
#[derive(Clone, Copy, Data)]
struct Body {
    key: data::Str<12>,
}
#[derive(Clone, Copy, PartialEq, Data)]
struct Drawn(u32);
components! { saved: [Body], looks: [Drawn], }
const KEYS: &[&str] = &[
    "global", "r0", "r1", "r2", "r3", "r4", "r5", "r6", "r7", "r8", "r9", "r10", "r11", "r12",
    "r13", "r14", "r15", "r16", "r17", "r18", "r19", "r20", "r21", "r22", "r23", "r24", "r25",
    "r26", "r27", "r28", "r29", "r30", "r31", "r32", "r33", "r34", "r35", "r36", "r37", "r38",
    "r39", "r40", "r41", "r42", "r43", "r44", "r45", "r46", "r47", "r48", "r49", "r50", "r51",
    "r52", "r53", "r54", "r55", "r56", "r57", "r58", "r59", "r60", "r61", "r62",
];
authored! { Listed { params: [], tables: [], looks: [Style => KEYS] } }
struct Picture;
impl Game for Picture {
    type Args = u32;
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(w: &mut World, n: &u32) {
        for i in 0..*n - 1 {
            w.spawn(Body {
                key: data::Str::new(&format!("r{i}")).unwrap(),
            });
        }
    }
    fn tick(_: &mut World, _: &Input, _: &u32) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Body>(w, |_, body, out| {
            let row = out.look_row::<Style>(body.key.as_str());
            out.look(Drawn(row.value));
        });
        p.global(|out| {
            let row = out.look_row::<Style>("global");
            out.instance("global").look(Drawn(row.value));
        });
    }
}
fn rows(n: u32, changed: Option<u32>) -> Rc<LookRows> {
    let mut rows = LookRows::default();
    for i in 0..n - 1 {
        rows.set(
            &format!("r{i}"),
            Style {
                value: i + u32::from(changed == Some(i)),
            },
        );
    }
    rows.set("global", Style { value: 0 });
    Rc::new(rows)
}
fn law(n: u32, seed: u8) {
    let mut sim = Sim::new::<Picture>(n, 1, Identity::default()).unwrap();
    let settings = Settings::default();
    sim.lend_look_rows(rows(n, None));
    assert_eq!(sim.present(&settings).scopes_rerun, u64::from(n));
    let rows = rows(n, Some(n / 2));
    sim.lend_look_rows(rows.clone());
    if seed == 1 {
        sim.inject(Fault::RerunEveryScope);
    }
    sim.reset_counters();
    if seed == 3 {
        sim.inject_present(PresentFault::ScanResourceUsers);
    }
    let report = sim.present(&settings);
    let visits = sim.present_work();
    assert!(
        visits.user_steps <= u64::from(2 * n.ilog2() + 2),
        "reader visits: {visits:?}"
    );
    assert!(visits.visited <= 12, "changed reader work: {visits:?}");
    assert_eq!(report.scopes_rerun, 1);
    assert_eq!(report.changed, 1);
    assert_eq!(sim.present(&settings).scopes_rerun, 0);
    let work = rows.work();
    if seed == 2 {
        sim.inject(Fault::RerunEveryScope);
    }
    sim.reset_counters();
    sim.present(&settings);
    assert_eq!(sim.present_work().user_steps, 0, "no reader visits at rest");
    assert!(sim.present_work().visited <= 4, "fixed group work at rest");
    assert_eq!(rows.work(), work, "a steady frame searches no look row");
    sim.lend_look_rows(rows.clone());
    assert_eq!(
        sim.present(&settings).scopes_rerun,
        0,
        "an equal part invalidates nothing"
    );
    println!(
        "rows={n} changed_scopes={} steady_scopes=0 equal_scopes=0 comparisons={} decodes={}",
        report.scopes_rerun, work.0, work.1
    );
    assert!(
        work.0 <= 2 * u64::from(n.ilog2() + 2),
        "one row search is logarithmic: {work:?}"
    );
    let mut changed_global = (*rows).clone();
    changed_global.set("global", Style { value: 9 });
    sim.lend_look_rows(Rc::new(changed_global));
    assert_eq!(
        sim.present(&settings).scopes_rerun,
        1,
        "the global reader depends on its row"
    );
}
#[test]
fn one_changed_reader_and_no_row_walk_at_rest() {
    for n in [8, 64] {
        law(n, 0);
    }
}
#[test]
fn seeded_all_readers_and_steady_search_are_refused() {
    for n in [8, 64] {
        for seed in [1, 2, 3] {
            assert!(catch_unwind(AssertUnwindSafe(|| law(n, seed))).is_err());
        }
    }
}

#[test]
fn restore_retains_the_latest_session_rows_and_checkpoint_bytes() {
    let mut sim = Sim::new::<Picture>(8, 1, Identity::default()).unwrap();
    sim.hold_confirmation();
    sim.lend_look_rows(rows(8, None));
    sim.present(&Settings::default());
    let before = sim.checkpoint();
    let bytes = before.open().save();
    sim.lend_look_rows(rows(8, Some(4)));
    let after = sim.checkpoint();
    assert_eq!(bytes, after.open().save());
    sim.advance(2, &Settings::default());
    sim.restore(&before).unwrap();
    sim.present(&Settings::default());
    let e = sim
        .world()
        .query::<&Body>()
        .iter()
        .find(|(_, b)| b.key.as_str() == "r4")
        .unwrap()
        .0;
    assert_eq!(sim.looks().get::<Drawn>(e).unwrap().0, 5);
}

#[test]
fn forks_and_opened_checkpoints_share_rows_without_pending_changes() {
    fn acceptance(seed: bool) {
        let mut parent = Sim::new::<Picture>(8, 1, Identity::default()).unwrap();
        parent.lend_look_rows(rows(8, None));
        parent.present(&Settings::default());
        let mut opened = parent.checkpoint().open();
        let mut fork = parent
            .fork(ForkBudget {
                ticks: 2,
                bytes: u64::MAX,
            })
            .unwrap();
        for child in [&mut opened, &mut fork] {
            if seed {
                child.lend_look_rows(Rc::new(LookRows::default()));
            }
            assert_eq!(child.present(&Settings::default()).scopes_rerun, 8);
            assert_eq!(child.present(&Settings::default()).scopes_rerun, 0);
        }
    }
    acceptance(false);
    assert!(catch_unwind(AssertUnwindSafe(|| acceptance(true))).is_err());
}

#[test]
fn colliding_value_keys_refuse_before_replacing_a_row() {
    let mut held = LookRows::default();
    held.set("k123e9a837ed6c9ad", Style { value: 1 });
    assert!(catch_unwind(AssertUnwindSafe(
        || held.set("k20f3c45db681bbef", Style { value: 2 })
    ))
    .is_err());
}
