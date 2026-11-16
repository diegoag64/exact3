//! A completion whose turn is refused is spent once and reported: never
//! delivered again, never lost.
use super::*;
const SOURCE: &str = "shape Row\n  id: number\ncomponent App\n  state d = 1\n  state z = 1\n  resource rows = later(d) as shape Row[]\n  action bump\n    d = d + 1\n  action blow\n    z = 0\n  task t mount\n    every(100, blow)\n  view\n    column\n      for row in rows key=1 / row.id\n        text `${row.id}` testId=`row-${row.id}`\n      for p in range(1 / z) key=p\n        text \"p\"\n";
fn reply(id: &str) -> crate::Outcome {
    crate::Outcome::Response(crate::Response {
        status: 200,
        headers: vec![],
        body: id.as_bytes().to_vec(),
    })
}
/// Each observer over the reply refused by an infinite row key; `seed`
/// mutates the runner after the refusal as a defect would leave it.
fn reply_case(seed: Option<&str>, f: &mut BTreeSet<String>) {
    let plan = contract::compile(SOURCE).unwrap();
    let mut r = boot(&plan, false);
    let ticket = r.take_requests().remove(0).ticket;
    let held = r.pending.clone();
    assert!(r.fulfill(ticket, reply("0")).unwrap().is_some());
    match seed {
        Some("twice") => r.pending = held,
        Some("lost") => r.resources[0].failed_args = None,
        _ => {}
    }
    let case = format!("completion/reply/{}", seed.unwrap_or("none"));
    record(f, &case, "spent", !r.holds(ticket) && !r.has_pending());
    let failed = r.failed_resources();
    let reported = matches!(failed[..], [("rows", why)] if why.contains("KeyKind"))
        && r.journal().any(|l| l.contains(" refused: "));
    record(f, &case, "reported", reported);
    record(f, &case, "not_asked_again", r.take_requests().is_empty());
    let batch = r.batch;
    let again = r.fulfill(ticket, reply("1"));
    record(
        f,
        &case,
        "delivered_once",
        matches!(again, Ok(None)) && r.batch == batch,
    );
    // One further accepted turn: a new ask, whose good reply lands.
    let next = r.act("bump", vec![]).is_ok() && {
        let t = r.take_requests();
        t.len() == 1
            && r.fulfill(t[0].ticket, reply("2"))
                .is_ok_and(|c| c.is_some())
    };
    record(
        f,
        &case,
        "following_turn",
        next && text(&r, "row-2") == Some("2".into()),
    );
}
/// A timer fire whose action is refused: spent, the clock at its time, the
/// timer due at its next time, and the next turn accepted.
fn fire_case(f: &mut BTreeSet<String>) {
    let plan = contract::compile(SOURCE).unwrap();
    let mut r = boot(&plan, false);
    let b = before(&r);
    let fired = r.advance_timed(150.0);
    assert!(fired.error.is_some() && fired.receipts.is_empty());
    refusal_observations(&r, &b, f, "completion/fire");
    let case = "completion/fire";
    let due = r.timer_due_ms();
    record(f, case, "spent", r.now_ms() == 100.0 && due == Some(200.0));
    let again = r.advance_timed(150.0);
    record(
        f,
        case,
        "delivered_once",
        again.error.is_none() && again.receipts.is_empty(),
    );
    record(f, case, "following_turn", r.act("bump", vec![]).is_ok());
}
#[test]
fn completions_are_spent_once_and_reported() {
    let mut f = BTreeSet::new();
    reply_case(None, &mut f);
    fire_case(&mut f);
    qualify(f, "");
}
#[test]
fn completion_seeds_are_refused() {
    for (seed, observer) in [("twice", "delivered_once"), ("lost", "reported")] {
        let mut f = BTreeSet::new();
        reply_case(Some(seed), &mut f);
        let line = format!("completion/reply/{seed}\t{observer}");
        assert!(f.contains(&line), "{seed} escaped: {f:?}");
        assert!(check_awaited(&f, &BTreeSet::new()).is_err());
    }
}
