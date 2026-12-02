//! A served collection's `current(items)` through the runner's answers: true at the window
//! read at the head, false from the turn that releases a reply's rows as a replace until
//! the window at the head it produced is shown, or, after a refusal that left the store as
//! it was, the window read after it; false after a refusal of code [`RECOVERY`], which
//! leaves the store's rows unknown. The seed leaves `current` as it was at the release.

use super::*;
use crate::runner::committed_tests::{collecting_from, collection, Collected};

const PRODUCTS: &str = r#"shape Product
  id: number
  title: string
source products() as shape Product[]
  url "https://products.example/items"
collection items: Product key id from products()
  order (id)
component Products
  view
    column
      list virtualized=true height=384 estimated-item-height=48
        for item in items
          row height=48
            text item.title
"#;

fn current(r: &Runner<Collected>) -> bool {
    r.slot("#collection:current:items") == Some(&Value::Bool(true))
}

fn head(seq: u64) -> Head {
    Head { seq, last_op: None }
}

/// The window at `seq` of rows 1 to `n`, answering the live read.
fn window(r: &mut Runner<Collected>, seq: u64, n: u32) {
    let (read, _) = collection(r).reading.expect("a read is live");
    let rows = (1..=n)
        .map(|k| Value::record(vec![Value::Number(k.into()), Value::str(&format!("P{k}"))]))
        .collect();
    let rows = Ok((head(seq), rows));
    r.origin_answer(OriginAnswer::Window { read, rows })
        .unwrap();
}

/// The defect a check is seeded with: none, `current` kept at the release, or set by a
/// window read before the release.
#[derive(Clone, Copy, PartialEq)]
enum Seeded {
    None,
    KeptAtRelease,
    Unfenced,
}

fn opened(seed: Seeded) -> Runner<Collected> {
    let mut r = collecting_from(PRODUCTS, |_, _| None, Draws::Live(Box::new(|| [7; 16])));
    let state = collection(&mut r);
    state.kept_current = seed == Seeded::KeptAtRelease;
    state.unfenced = seed == Seeded::Unfenced;
    r.origin_answer(OriginAnswer::Opened(Ok(head(1)))).unwrap();
    r
}

fn served(seed: Seeded) -> Runner<Collected> {
    let mut r = opened(seed);
    window(&mut r, 1, 1);
    assert!(current(&r), "the first window is the store's");
    r
}

/// The reply's rows released as a replace: `current` must be false from here.
fn released(r: &mut Runner<Collected>) -> Result<(), String> {
    r.origin_answer(OriginAnswer::Sourced).unwrap();
    match current(r) {
        true => Err("current while a released replace may land unseen".into()),
        false => Ok(()),
    }
}

fn recovery() -> PortRefusal {
    PortRefusal {
        code: RECOVERY,
        message: "reopen and reconcile the pending operation".into(),
        reason: "RecoveryRequired".into(),
    }
}

fn check(seed: Seeded) -> Result<(), String> {
    let mut r = served(seed);
    released(&mut r)?;
    r.origin_answer(OriginAnswer::Served(Ok(head(2)))).unwrap();
    assert!(!current(&r), "current over rows a landed replace replaced");
    window(&mut r, 2, 3);
    assert!(current(&r), "the window at the replace's head");
    // A refusal of code `RECOVERY` after a real release: `current` stays false.
    let mut r = served(seed);
    released(&mut r)?;
    r.origin_answer(OriginAnswer::Served(Err(recovery())))
        .unwrap();
    if current(&r) {
        return Err("current over rows the store may have replaced".into());
    }
    assert!(
        collection(&mut r).reading.is_none(),
        "no window of unknown rows"
    );
    // The first window's read is out when the rows are released, and its window arrives
    // after the replace settled unknown.
    let mut r = opened(seed);
    released(&mut r)?;
    r.origin_answer(OriginAnswer::Served(Err(recovery())))
        .unwrap();
    window(&mut r, 1, 1);
    if current(&r) {
        return Err("current from a window read before the release".into());
    }
    let mut r = served(seed);
    released(&mut r)?;
    let busy = PortRefusal {
        code: "collection-served",
        message: "the store is busy; retry when it is available".into(),
        reason: "Port".into(),
    };
    r.origin_answer(OriginAnswer::Served(Err(busy))).unwrap();
    assert!(
        !current(&r),
        "current before a window shows the head that stood"
    );
    window(&mut r, 1, 1);
    assert!(
        current(&r),
        "the window read after the refusal, at the head that stood"
    );
    Ok(())
}

#[test]
fn current_is_false_from_a_release_until_the_window_at_its_head() {
    check(Seeded::None).unwrap();
}

/// Each seed fails the check for its own reason.
#[test]
fn seeded_currents_fail_the_check_each_for_its_own_reason() {
    for (seed, reason) in [
        (
            Seeded::KeptAtRelease,
            "current while a released replace may land unseen",
        ),
        (
            Seeded::Unfenced,
            "current from a window read before the release",
        ),
    ] {
        assert_eq!(check(seed).unwrap_err(), reason);
    }
}

/// A give-up leaves one read owed, and nothing at rest: after a refusal of code
/// [`RECOVERY`] no read is out, the next viewport demand reads the store, and its window,
/// past the settled head, shows the rows and sets `current`; the replace's failure stands.
fn retaken(no_retake: bool) -> Result<(), String> {
    let mut r = served(Seeded::None);
    collection(&mut r).no_retake = no_retake;
    released(&mut r)?;
    r.origin_answer(OriginAnswer::Served(Err(recovery())))
        .unwrap();
    assert!(
        collection(&mut r).reading.is_none(),
        "nothing is read at rest"
    );
    collection(&mut r).set_viewport(480.0);
    if collection(&mut r).reading.is_none() {
        return Err("no read owed after a give-up".into());
    }
    window(&mut r, 2, 3);
    assert!(current(&r), "the window of the store's head");
    let failure = r.slot("#collection:failure:items");
    let stands = matches!(failure, Some(Value::Option(Some(_))));
    assert!(stands, "a replace's failure stands: {failure:?}");
    Ok(())
}

#[test]
fn a_give_up_leaves_one_read_owed_to_the_next_demand() {
    retaken(false).unwrap();
}

/// Seed: a give-up owes no read; the rows stay older than the store's.
#[test]
fn seeded_a_give_up_that_owes_no_read_fails_the_check() {
    assert_eq!(retaken(true).unwrap_err(), "no read owed after a give-up");
}

fn busy() -> PortRefusal {
    PortRefusal {
        code: "collection-served",
        message: "the store is busy; retry when it is available".into(),
        reason: "Port".into(),
    }
}

fn failure(r: &Runner<Collected>) -> Option<&Value> {
    r.slot("#collection:failure:items")
}

/// The first window gives up while the request is out, which owes a read; the reply's
/// replace is then refused busy, and the read that refusal demands shows the unchanged
/// head: the replace's failure stands.
#[test]
fn a_read_after_a_refused_replace_keeps_the_replace_failure() {
    let mut r = opened(Seeded::None);
    let (read, _) = collection(&mut r).reading.expect("the first read");
    let gave_up = Err(PortRefusal {
        code: "collection-window",
        message: "the store refused the read".into(),
        reason: "Store".into(),
    });
    r.origin_answer(OriginAnswer::Window {
        read,
        rows: gave_up,
    })
    .unwrap();
    released(&mut r).unwrap();
    r.origin_answer(OriginAnswer::Served(Err(busy()))).unwrap();
    let refused = failure(&r).cloned();
    assert!(
        matches!(refused, Some(Value::Option(Some(_)))),
        "{refused:?}"
    );
    window(&mut r, 1, 1);
    assert!(current(&r), "the window at the head that stood");
    assert_eq!(
        failure(&r),
        refused.as_ref(),
        "the replace's failure stands"
    );
}

/// A give-up's owed read is taken once: two viewports and then a scroll's demand read
/// once between them.
fn taken_once(retake_kept: bool) -> Result<(), String> {
    let mut r = served(Seeded::None);
    collection(&mut r).retake_kept = retake_kept;
    released(&mut r)?;
    r.origin_answer(OriginAnswer::Served(Err(recovery())))
        .unwrap();
    let before = collection(&mut r).counts().reads;
    collection(&mut r).set_viewport(480.0);
    collection(&mut r).set_viewport(528.0);
    collection(&mut r).take_owed_read();
    match collection(&mut r).counts().reads - before {
        1 => Ok(()),
        n => Err(format!("{n} reads for one owed")),
    }
}

#[test]
fn the_owed_read_is_taken_once() {
    taken_once(false).unwrap();
}

/// Seed: the owed read stays owed after it is taken.
#[test]
fn seeded_an_owed_read_that_stays_owed_fails_the_check() {
    assert_eq!(taken_once(true).unwrap_err(), "3 reads for one owed");
}

/// The request fails before any rows are released (offline, an HTTP error, a body that does
/// not decode) while the open's first window is still out: that window shows the store's
/// rows and sets `current`. Only a released replace fences the reads before it.
#[test]
fn a_request_refused_before_any_release_leaves_the_first_window_current() {
    let mut r = opened(Seeded::None);
    r.origin_answer(OriginAnswer::Served(Err(busy()))).unwrap();
    window(&mut r, 1, 1);
    assert!(current(&r), "the first window is the store's");
    assert!(
        matches!(failure(&r), Some(Value::Option(Some(_)))),
        "the request's failure stands"
    );
}
