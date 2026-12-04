//! A commit that is refused or rolled back records no pair beside any receipt.
use super::*;
use crate::instance::collection::CollectionFeedback;
use crate::instance::RefusalFault;
use std::{cell::RefCell, rc::Rc};

const SOURCE: &str = "component App
  view
    list virtualized=true height=320 width=320 estimated-item-height=40 testId=\"list\"
      for i in range(400) key=i
        column height=40
          text `a ${i}`
          text `b ${i}`
";

/// One report moving the window to `top`, and its result's refusal.
fn report(r: &mut Runner<()>, top: f64) -> Option<String> {
    let c = &r.collections()[0];
    let facts = CollectionFeedback {
        view: c.view,
        revision: c.revision,
        scroll_sequence: c.scroll_sequence + 1,
        offset: top,
        port_cross: 640.,
        port_main: 320.,
        cross: 640.,
        padding: [0.0; 2],
        measurements: vec![],
        focus_view: None,
        interaction_view: None,
    };
    match r.collection_feedback(facts) {
        Ok(result) => result.error.map(|e| format!("{e:?}")),
        Err(e) => Some(format!("{e:?}")),
    }
}

fn recorded(r: &Runner<()>, since: u64) -> usize {
    r.kernel.replaced_since(since).map(|(_, p)| p.len()).sum()
}

#[test]
fn a_refused_commit_records_no_pair() {
    let plan = contract::compile(SOURCE).unwrap();
    let kernel = exact_kernel::Kernel::with_monospace();
    let mut r = Runner::boot(plan, (), kernel, Default::default(), "/").unwrap();
    r.set_row_pairing(true);
    let start = r.kernel.epoch();
    assert_eq!(report(&mut r, 400.), None);
    assert!(recorded(&r, start) > 0, "an accepted move pairs");
    let (before, epoch) = (recorded(&r, 0), r.kernel.epoch());
    for point in ["apply"] {
        r.refusal_fault = Some(Rc::new(RefCell::new(RefusalFault {
            point,
            skip: 0,
            hits: 0,
            operations: Vec::new(),
        })));
        assert!(report(&mut r, 800.).is_some(), "the commit is refused");
        r.refusal_fault = None;
        assert_eq!(r.kernel.epoch(), epoch, "nothing committed");
        assert_eq!(recorded(&r, 0), before, "a refused commit recorded a pair");
        assert!(r.renewed.is_empty(), "the refused update's pairs are held");
    }
    assert_eq!(report(&mut r, 800.), None);
    assert!(recorded(&r, epoch) > 0, "the move pairs once accepted");
}

/// A host that publishes ordinary receipts never asks for pairs: its list commits make no
/// ring of pairs in the kernel, and its rows are destroyed and built unpaired. The ask of the
/// publisher of row pairs makes the ring, and the next move pairs. Development builds read
/// the ring.
#[cfg(debug_assertions)]
#[test]
fn list_commits_make_no_ring_until_a_publisher_asks() {
    let plan = contract::compile(SOURCE).unwrap();
    let kernel = exact_kernel::Kernel::with_monospace();
    let mut r = Runner::boot(plan, (), kernel, Default::default(), "/").unwrap();
    let start = r.kernel.epoch();
    assert_eq!(report(&mut r, 400.), None);
    assert!(r.kernel.epoch() > start, "the move committed");
    assert!(
        !r.kernel.holds_pairs(),
        "a list commit made a ring nothing asked for"
    );
    let epoch = r.kernel.epoch();
    assert!(r.kernel.ask_pairs().pairs_asked());
    assert_eq!(report(&mut r, 800.), None);
    assert!(
        recorded(&r, epoch) > 0,
        "the asked kernel pairs the next move"
    );
}
