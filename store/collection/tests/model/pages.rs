use crate::{
    fixture::*,
    order::{attach, contains},
    reference::{Commit, Reference},
};
use exact_collection_api::*;
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Server {
    position: u64,
    rows: BTreeMap<String, Message>,
}

impl Server {
    pub(super) fn put(&mut self, id: &str, sent_at: f64) -> Delta {
        self.position += 1;
        let message = Message::from_row(message(id, sent_at));
        self.rows.insert(id.into(), message.clone());
        delta(DeltaEdit::Put(message.row()))
    }

    pub(super) fn remove(&mut self, id: &str) {
        self.position += 1;
        self.rows.remove(id);
    }

    pub(super) fn page(&self, ticket: Ticket) -> Delta {
        let collection = SCHEMA.collection(ticket.collection).unwrap();
        let rows = self
            .rows
            .values()
            .cloned()
            .map(Message::row)
            .filter(|row| {
                let row = attach(collection, row.clone()).unwrap();
                contains(collection, &ticket.span, &row.at.position)
            })
            .collect();
        Delta {
            collection: ticket.collection,
            edit: DeltaEdit::Replace(Page {
                ticket,
                served_position: Some(self.position.to_be_bytes().to_vec()),
                rows,
            }),
        }
    }
}

fn accepted(
    reference: &mut Reference<'_>,
    seq: u64,
    deltas: impl IntoIterator<Item = Delta>,
) -> Counts {
    let reply = roundtrip(&reference.apply(roundtrip(&batch(seq, deltas))));
    let ApplyReply::Accepted(Ack {
        seq: number,
        counts,
        durability,
    }) = reply
    else {
        panic!("{reply:?}")
    };
    assert_eq!((number, durability), (seq, Durability::Strict));
    counts
}

fn refusal(reference: &mut Reference<'_>, input: Batch, error: Refusal) {
    let state = reference.state.clone();
    assert_eq!(
        roundtrip(&reference.apply(input)),
        ApplyReply::Refused(error)
    );
    assert_eq!(reference.state, state);
}

fn mark(span: Span, coverage: Coverage) -> Delta {
    delta(DeltaEdit::Mark(Mark { span, coverage }))
}

fn location(id: &str, time: f64) -> Position {
    attach(SCHEMA.collection(MESSAGES).unwrap(), message(id, time))
        .unwrap()
        .at
        .position
}

pub(super) fn split() -> (Span, Span) {
    let cut = Cut::Before(location("", 0.0));
    (
        Span {
            hi: cut.clone(),
            ..all()
        },
        Span { lo: cut, ..all() },
    )
}

fn lookup(reference: &Reference<'_>, id: &str) -> Option<Row> {
    reference
        .lookup(MESSAGES, key(id))
        .unwrap()
        .map(|row| row.row.clone())
}

#[test]
fn later_server_page_preserves_local_changes_and_clears_empty_tail() {
    let mut reference = Reference::new(&SCHEMA, 1);
    let mut server = Server::default();
    accepted(
        &mut reference,
        1,
        [
            server.put("same", 0.0),
            server.put("moved", 1.0),
            server.put("vanished", 2.0),
            server.put("tail", 3.0),
        ],
    );
    let ticket = reference.begin(MESSAGES, all()).unwrap();
    assert_eq!(ticket.captured_seq, 1);
    let in_flight = server.put("late\0", 7.0);
    let replay = server.put("from page", 9.0);
    server.remove("tail");
    let page = server.page(ticket);
    accepted(
        &mut reference,
        2,
        [
            delta(DeltaEdit::Put(message("same", 0.0))),
            delta(DeltaEdit::Put(message("moved", -1.0))),
            delta(DeltaEdit::Remove(key("vanished"))),
            delta(DeltaEdit::Remove(key("late\0"))),
        ],
    );
    accepted(&mut reference, 3, [page]);
    assert_eq!(lookup(&reference, "same"), Some(message("same", 0.0)));
    assert_eq!(lookup(&reference, "moved"), Some(message("moved", -1.0)));
    for id in ["vanished", "tail", "late\0"] {
        assert_eq!(lookup(&reference, id), None);
    }
    let counts = accepted(&mut reference, 4, [in_flight.clone(), replay]);
    assert_eq!((counts.inserted, counts.identical), (1, 1));
    assert_eq!(accepted(&mut reference, 5, [in_flight]).identical, 1);
    assert_eq!(lookup(&reference, "late\0"), Some(message("late\0", 7.0)));
    let empty = Server::default().page(reference.begin(MESSAGES, all()).unwrap());
    accepted(&mut reference, 6, [empty]);
    assert!(reference.state.collections[&MESSAGES].live.is_empty());
    assert_eq!(reference.state.collections[&MESSAGES].intervals, [all()]);
}

#[test]
fn disjoint_move_through_hole_retires_ticket_and_refills_at_capture() {
    let mut server = Server::default();
    let mut reference = Reference::new(&SCHEMA, 1);
    let (older, newer) = split();
    accepted(&mut reference, 1, [server.put("move", 1.0)]);
    let old_page = server.page(reference.begin(MESSAGES, newer.clone()).unwrap());
    let moving = delta(DeltaEdit::Put(message("move", -2.0)));
    let effect = batch(2, [moving, mark(older.clone(), Coverage::Hole)]);
    let before = reference.state.clone();
    assert_eq!(
        reference.apply_with(roundtrip(&effect), Commit::Abort),
        ApplyReply::Refused(Refusal::Aborted)
    );
    assert_eq!(reference.state, before);
    assert!(matches!(
        reference.apply(roundtrip(&effect)),
        ApplyReply::Accepted(_)
    ));
    refusal(&mut reference, batch(3, [old_page]), Refusal::StaleTicket);
    assert_eq!(lookup(&reference, "move"), None);
    server.put("move", -2.0);
    let fresh = reference.begin(MESSAGES, older).unwrap();
    assert_eq!(fresh.captured_seq, 2);
    accepted(&mut reference, 3, [server.page(fresh)]);
    assert_eq!(lookup(&reference, "move"), Some(message("move", -2.0)));
}

#[test]
fn newer_overlapping_page_retires_older_and_disjoint_pages_can_share_a_key() {
    let mut reference = Reference::new(&SCHEMA, 1);
    let mut server = Server::default();
    accepted(&mut reference, 1, [server.put("overlap", 1.0)]);
    let older = server.page(reference.begin(MESSAGES, all()).unwrap());
    accepted(&mut reference, 2, [server.put("point", 2.0)]);
    let newer = reference.begin(MESSAGES, all()).unwrap();
    server.remove("overlap");
    accepted(&mut reference, 3, [server.page(newer)]);
    refusal(&mut reference, batch(4, [older]), Refusal::StaleTicket);
    assert_eq!(lookup(&reference, "overlap"), None);
    assert_eq!(lookup(&reference, "point"), Some(message("point", 2.0)));

    for first_low in [true, false] {
        let mut reference = Reference::new(&SCHEMA, 1);
        let mut server = Server::default();
        let (low, high) = split();
        let earlier = reference.begin(MESSAGES, low).unwrap();
        accepted(
            &mut reference,
            1,
            [delta(DeltaEdit::Remove(key("unrelated")))],
        );
        let later = reference.begin(MESSAGES, high).unwrap();
        server.put("traveler", -1.0);
        let from_low = server.page(earlier);
        server.put("traveler", 1.0);
        let from_high = server.page(later);
        let pages = if first_low {
            [from_low, from_high]
        } else {
            [from_high, from_low]
        };
        for (i, page) in pages.into_iter().enumerate() {
            accepted(&mut reference, 2 + i as u64, [page]);
        }
        assert_eq!(
            lookup(&reference, "traveler"),
            Some(message("traveler", 1.0))
        );
    }
}

#[test]
fn gaps_refusals_repeats_and_unknown_outcomes_recover_one_head() {
    for commit in [
        Commit::LoseReply { installed: true },
        Commit::LoseReply { installed: false },
        Commit::HostFailure { installed: false },
        Commit::HostFailure { installed: true },
    ] {
        let mut reference = Reference::new(&SCHEMA, 1);
        let row = delta(DeltaEdit::Put(message("a", -1.0)));
        let mut input = batch(1, [row.clone()]);
        input.state = SourceState::Advance(Advance {
            expected: vec![],
            next: vec![4, 0],
        });
        let live_ticket = reference.begin(ARCHIVE, all()).unwrap();
        let other_ticket = reference.begin(OTHER_MESSAGES, all()).unwrap();
        let mut bad = input.clone();
        bad.seq = 2;
        refusal(&mut reference, bad, Refusal::Gap(1));
        let mut bad = input.clone();
        bad.state = SourceState::Advance(Advance {
            expected: vec![99],
            next: vec![6],
        });
        refusal(&mut reference, bad, Refusal::StatePrecondition);
        let mut bad = input.clone();
        bad.deltas
            .push(delta(DeltaEdit::Remove(vec![Value::Boolean(false)])));
        refusal(&mut reference, bad, Refusal::WrongKey);
        let reply = roundtrip(&reference.apply_with(roundtrip(&input), commit));
        let refused = match commit {
            Commit::LoseReply { .. } => Refusal::LostReply,
            Commit::HostFailure { .. } => Refusal::HostFailure,
            Commit::Accept | Commit::Abort | Commit::Busy => unreachable!(),
        };
        assert_eq!(reply, ApplyReply::Refused(refused));
        assert!(reference.state.tickets.is_empty());
        assert_eq!(reference.cancel(&live_ticket), Err(Refusal::StaleTicket));
        assert_eq!(reference.cancel(&other_ticket), Err(Refusal::StaleTicket));
        refusal(&mut reference, batch(1, []), Refusal::LostAuthority);
        let (frozen, recovered) = reference.recover(2).unwrap();
        assert_eq!(frozen, input);
        if matches!(
            commit,
            Commit::LoseReply { installed: false } | Commit::HostFailure { installed: false }
        ) {
            assert_eq!((recovered.head, recovered.tokens), (0, vec![]));
            assert_eq!(lookup(&reference, "a"), None);
            accepted(&mut reference, 1, [row]);
        } else {
            assert_eq!((recovered.head, recovered.tokens), (1, vec![4, 0]));
            assert_eq!(lookup(&reference, "a"), Some(message("a", -1.0)));
            assert_eq!(
                reference.apply(batch(1, [delta(DeltaEdit::Remove(key("a")))])),
                ApplyReply::Repeated(1)
            );
        }
        assert_eq!(lookup(&reference, "a"), Some(message("a", -1.0)));
    }
}

#[test]
fn malformed_pages_and_aborts_preserve_all_staged_records() {
    let mut reference = Reference::new(&SCHEMA, 1);
    accepted(
        &mut reference,
        1,
        [
            mark(all(), Coverage::Loaded),
            delta(DeltaEdit::Put(message("kept", 1.0))),
        ],
    );
    let ticket = reference.begin(MESSAGES, all()).unwrap();
    let invalid = delta(DeltaEdit::Replace(Page {
        ticket: ticket.clone(),
        served_position: None,
        rows: vec![message("repeated", 1.0), message("repeated", 2.0)],
    }));
    // Earlier changes retire the ticket and update coverage only if the whole batch commits.
    let edits = [delta(DeltaEdit::Remove(key("kept"))), invalid];
    refusal(&mut reference, batch(2, edits), Refusal::WrongPage);
    let valid = Server::default().page(ticket);
    let before = reference.state.clone();
    assert_eq!(
        reference.apply_with(roundtrip(&batch(2, [valid.clone()])), Commit::Abort),
        ApplyReply::Refused(Refusal::Aborted),
    );
    assert_eq!(reference.state, before);
    accepted(&mut reference, 2, [valid]);
    assert_eq!(lookup(&reference, "kept"), None);
}

#[test]
fn page_omission_protects_a_key_from_an_older_disjoint_page() {
    let mut reference = Reference::new(&SCHEMA, 1);
    let mut server = Server::default();
    let (low, high) = split();
    accepted(&mut reference, 1, [server.put("traveler", -1.0)]);
    let older = reference.begin(MESSAGES, high).unwrap();
    accepted(&mut reference, 2, [server.put("newer", -2.0)]);
    let newer = reference.begin(MESSAGES, low).unwrap();
    server.put("traveler", 1.0);
    accepted(&mut reference, 3, [server.page(newer)]);
    assert_eq!(lookup(&reference, "traveler"), None);
    accepted(&mut reference, 4, [server.page(older)]);
    assert_eq!(lookup(&reference, "traveler"), None);
}

#[test]
fn anchor_follows_a_move_then_uses_successor_or_loaded_predecessor() {
    let mut reference = Reference::new(&SCHEMA, 1);
    accepted(
        &mut reference,
        1,
        [
            mark(all(), Coverage::Loaded),
            delta(DeltaEdit::Put(message("a", 1.0))),
            delta(DeltaEdit::Put(message("b", 2.0))),
            delta(DeltaEdit::Put(message("c", 3.0))),
        ],
    );
    let at = |reference: &Reference<'_>, id| {
        reference
            .lookup(MESSAGES, key(id))
            .unwrap()
            .unwrap()
            .at
            .clone()
    };
    let demand_at_b = demand(Anchor::At(at(&reference, "b")));
    accepted(
        &mut reference,
        2,
        [delta(DeltaEdit::Put(message("b", 0.0)))],
    );
    let answer = reference
        .window(&roundtrip(&demand_at_b), [false; 2])
        .unwrap();
    assert_eq!(answer.anchor, Some(at(&reference, "b")));
    let old_c = at(&reference, "c");
    accepted(
        &mut reference,
        3,
        [
            delta(DeltaEdit::Remove(key("b"))),
            delta(DeltaEdit::Remove(key("c"))),
        ],
    );
    for demand in [demand_at_b, demand(Anchor::At(old_c))] {
        assert_eq!(
            reference.window(&demand, [false; 2]).unwrap().anchor,
            Some(at(&reference, "a"))
        );
    }
    let (low, high) = split();
    let before_a = Cut::Before(location("a", 1.0));
    accepted(
        &mut reference,
        4,
        [
            mark(
                Span {
                    hi: before_a.clone(),
                    ..high
                },
                Coverage::Hole,
            ),
            mark(
                Span {
                    lo: Cut::Before(location("zz", -1.0)),
                    ..low
                },
                Coverage::Hole,
            ),
        ],
    );
    let inside_gap = Located {
        identity: Identity {
            collection: MESSAGES,
            key: key("seeking"),
        },
        position: location("seeking", 0.0),
    };
    let answer = reference
        .window(&demand(Anchor::At(inside_gap)), [false; 2])
        .unwrap();
    assert_eq!(
        (
            answer.anchor,
            answer.low.state,
            answer.high.state,
            answer.rows
        ),
        (None, EdgeState::Hole, EdgeState::Hole, vec![])
    );
}

#[test]
fn visible_demand_refuses_rows_or_bytes_before_trimming_overscan() {
    let mut reference = Reference::new(&SCHEMA, 1);
    accepted(
        &mut reference,
        1,
        std::iter::once(mark(all(), Coverage::Loaded))
            .chain((0..260).map(|n| delta(DeltaEdit::Put(message(&n.to_string(), f64::from(n)))))),
    );
    let mut view = demand(Anchor::Start);
    view.after = 256;
    assert_eq!(
        reference.window(&view, [false; 2]),
        Err(Refusal::OversizeDemand(DemandSize {
            size: Size {
                actual: 257,
                limit: 256
            },
            before: 0,
            after: 255,
        }))
    );
    view.after = 254;
    let answer = reference.window(&view, [false; 2]).unwrap();
    assert_eq!(answer.rows.len(), 256);
    assert_eq!(answer.high.state, EdgeState::Loaded);

    let mut reference = Reference::new(&SCHEMA, 1);
    let big = "x".repeat(2 * 1024 * 1024);
    for (index, id) in ["a", "b", "c"].into_iter().enumerate() {
        let mut m = Message::from_row(message(id, 1.0));
        m.text = big.clone();
        accepted(
            &mut reference,
            index as u64 + 1,
            [
                mark(all(), Coverage::Loaded),
                delta(DeltaEdit::Put(m.row())),
            ],
        );
    }
    view.after = 1;
    let Err(Refusal::OversizeDemand(DemandSize {
        size: Size { actual, limit },
        before,
        after,
    })) = reference.window(&view, [false; 2])
    else {
        panic!("visible body bytes exceed the run limit");
    };
    assert_eq!(limit, 4 * 1024 * 1024);
    assert!(actual > limit);
    assert_eq!((before, after), (0, 0));
    view.before = before;
    view.after = after;
    let answer = reference.window(&view, [false; 2]).unwrap();
    assert_eq!(answer.rows.len(), 1);
    assert_eq!(answer.high.state, EdgeState::Loaded);
}

#[test]
fn lease_seeks_last_resolved_position_after_move_and_remove() {
    use crate::drive::{apply, present, Drive, Step};
    let mut run = Drive::new();
    run.step(apply(
        1,
        [mark(all(), Coverage::Loaded)].into_iter().chain(
            [("p", 0.0), ("a", 1.0), ("b", 2.0), ("d", 2.5)]
                .map(|(id, time)| delta(DeltaEdit::Put(message(id, time)))),
        ),
    ));
    let at = run
        .reference
        .lookup(MESSAGES, key("b"))
        .unwrap()
        .unwrap()
        .at
        .clone();
    run.step(Step::Open(demand(Anchor::At(at))));
    run.run(present());
    run.step(apply(2, [delta(DeltaEdit::Put(message("b", 0.5)))]));
    run.run(present());
    run.step(apply(3, [delta(DeltaEdit::Remove(key("b")))]));
    run.run(present());
    assert_eq!(
        run.presented_anchor().identity.key,
        key("a"),
        "removed anchor sought its original position"
    );
}

#[test]
fn oversize_window_refusal_carries_a_smaller_demand() {
    let mut reference = Reference::new(&SCHEMA, 1);
    accepted(
        &mut reference,
        1,
        std::iter::once(mark(all(), Coverage::Loaded))
            .chain((0..260).map(|n| delta(DeltaEdit::Put(message(&n.to_string(), f64::from(n)))))),
    );
    let mut demand = demand(Anchor::Start);
    demand.after = 256;
    let refusal = reference.window(&demand, [false; 2]).unwrap_err();
    let packet = encode(&SCHEMA, &refusal).unwrap();
    assert_eq!(
        packet.len(),
        27,
        "missing smaller before/after demand in size refusal"
    );
    assert_eq!(&packet[19..], &[0, 0, 0, 0, 0, 0, 0, 255]);
}

#[test]
fn byte_refusal_keeps_the_largest_contiguous_demand_on_both_sides() {
    let mut reference = Reference::new(&SCHEMA, 1);
    accepted(&mut reference, 1, [mark(all(), Coverage::Loaded)]);
    for (n, mib) in [1, 1, 0, 1, 3].into_iter().enumerate() {
        let mut m = Message::from_row(message(&n.to_string(), n as f64));
        m.text = "x".repeat(mib * 1024 * 1024);
        accepted(
            &mut reference,
            2 + n as u64,
            [delta(DeltaEdit::Put(m.row()))],
        );
    }
    let anchor = reference
        .lookup(MESSAGES, key("2"))
        .unwrap()
        .unwrap()
        .at
        .clone();
    let mut view = demand(Anchor::At(anchor));
    view.before = 2;
    view.after = 2;
    let Err(Refusal::OversizeDemand(sizing)) = reference.window(&view, [false; 2]) else {
        panic!("oversize visible bytes were accepted");
    };
    assert_eq!(sizing.size.limit, 4 * 1024 * 1024);
    assert!(sizing.size.actual > sizing.size.limit);
    assert_eq!((sizing.before, sizing.after), (2, 1));
    view.before = sizing.before;
    view.after = sizing.after;
    let rows = reference.window(&view, [false; 2]).unwrap().rows;
    assert_eq!(
        rows.iter()
            .map(|row| row.at.identity.key.clone())
            .collect::<Vec<_>>(),
        ["0", "1", "2", "3"].map(key)
    );
}
