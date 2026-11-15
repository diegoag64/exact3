use super::*;
use exact_runner::instance::{Ids, InstanceWork, SiteIndex, Update};

fn measure(count: usize, full: bool) -> (InstanceWork, usize) {
    let s = Shell::new(&app("rows"), 1).unwrap();
    let mut state = s.state;
    let i = s
        .plan
        .slots
        .iter()
        .position(|r| s.plan.str(r.name) == "rows")
        .unwrap();
    state.slots[i] = Value::list((1..=count).map(|i| Value::Number(i as f64)).collect());
    let sites = SiteIndex::new(&s.plan);
    let mut ids = Ids::default();
    state.with_env(&s.plan, &s.strings, None, |env| {
        let mut u = Update::new(env, &sites, &mut ids);
        let mut tree = Tree::create(&mut u).unwrap();
        drop(u);
        state.memo.begin();
        let mut u = Update::new(env, &sites, &mut ids);
        u.full = full;
        tree.update(&mut u).unwrap();
        (u.work, u.ops.len())
    })
}
fn quiet((work, ops): &(InstanceWork, usize)) -> bool {
    work.nodes_visited == 0 && work.rows_scanned == 0 && work.bindings_evaluated == 0 && *ops == 0
}

#[test]
fn ordinary_tree_update_at_ten_a_thousand_and_ten_thousand_rows() {
    for count in [10, 1_000, 10_000] {
        let measured = measure(count, false);
        println!(
            "ordinary rows={count} work={:?} ops={}",
            measured.0, measured.1
        );
        assert!(quiet(&measured), "{measured:?}");
    }
}
#[test]
fn seeded_full_update_is_refused_by_quiet_work_check() {
    assert!(quiet(&measure(10, false)));
    assert!(!quiet(&measure(10, true)));
}

#[test]
fn checkpoint_comparison_refuses_ticket_allocator_memo_and_work_leaks() {
    for seed in [
        None,
        Some(Seed::Consume),
        Some(Seed::Allocator),
        Some(Seed::Leak),
        Some(Seed::Released),
    ] {
        let mut shell = Shell::new(&app("reply"), 1).unwrap();
        shell.open("/").unwrap();
        let work = shell.take_work().remove(0);
        shell.seed = seed;
        let before = shell.checkpoint_fingerprint().unwrap();
        assert_eq!(
            shell.deliver(&work.capability, reply(0)),
            Verdict::CommitRefused
        );
        assert_eq!(
            before == shell.checkpoint_fingerprint().unwrap(),
            seed.is_none()
        );
    }
}
