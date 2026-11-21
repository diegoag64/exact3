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

/// A shell's checkpoint, with what two shells differ in by construction
/// (heap addresses and their kernel holder's id, which no turn writes) removed.
pub(super) fn print(s: &Shell) -> String {
    let strip = |text: String, mark: &str, radix: u32| {
        text.split(mark)
            .map(|part| part.trim_start_matches(|c: char| c.is_digit(radix)))
            .collect::<String>()
    };
    let text = String::from_utf8(s.checkpoint_fingerprint().unwrap()).unwrap();
    strip(strip(text, "0x", 16), "Holder { id: ", 10)
}

/// The "reply" app after its first reply is spent under the given cause,
/// following a turn refused before it did anything (a kernel batch is
/// numbered by its turn): what a refused reply must leave.
pub(super) fn spent_alone(cause: &str, epoch: &reply_authority::ReplyEpoch) -> String {
    let mut s = Shell::new(&app("reply"), 1).unwrap();
    s.state.reply_epoch = epoch.clone();
    s.open("/").unwrap();
    let ticket = Shell::info(&s.take_work().remove(0).capability).ticket;
    let target = s.state.issued[&ticket].0.clone();
    let refused = s.turn(Cause::Deliver(ticket), |_, _, _, _| Err(cause.into()));
    assert_eq!(refused, Verdict::CommitRefused);
    s.spend(ticket, &target);
    print(&s)
}

/// A refused reply leaves the shell exactly as spending it alone would: the
/// refused turn rolls back whole, and the reply is consumed with its target
/// failed (LLP 1172.005 E12).
#[test]
fn checkpoint_comparison_refuses_ticket_allocator_work_and_spend_leaks() {
    for seed in [
        None,
        Some(Seed::KeepRefused),
        Some(Seed::SilentSpend),
        Some(Seed::Allocator),
        // A leaked memo is rebuilt by the spend's own commit; a refused press
        // shows it (`seeded_refused_memo_leak_is_refused`).
        Some(Seed::Released),
    ] {
        let mut shell = Shell::new(&app("reply"), 1).unwrap();
        shell.open("/").unwrap();
        let work = shell.take_work().remove(0);
        shell.seed = seed;
        assert_eq!(
            shell.deliver(&work.capability, reply(0)),
            Verdict::CommitRefused
        );
        let cause = "a value is not a finite number";
        assert_eq!(
            spent_alone(
                &refusal(&shell).unwrap_or(cause.into()),
                &shell.state.reply_epoch
            ) == print(&shell),
            seed.is_none(),
            "{:?}",
            seed.map(|s| s as u8)
        );
    }
}

/// The cause a refused reply's target was failed with.
pub(super) fn refusal(s: &Shell) -> Option<String> {
    s.state.resources[0]
        .failed
        .as_ref()
        .map(|f| f.message.clone())
}
