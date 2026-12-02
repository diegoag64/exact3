use crate::{
    durable::{audit_order, Fault, FaultStore},
    fixture::*,
    marks::{cut, mark, put},
    order::cut_cmp,
    pages::{split, Server},
    reference::{Commit, Reference},
};
use exact_collection::Engine;
use exact_collection_api::*;
use exact_store_api::{Store, StoreDirectory};
use exact_store_memory::Directories;
use std::{path::Path, time::Instant};

struct Trial<S> {
    schema: &'static Descriptor<'static>,
    engine: Engine<'static, FaultStore<S>>,
    reference: Reference<'static>,
    cuts: Vec<Cut>,
    keys: Vec<Key>,
    accepted: usize,
    refused: usize,
}

impl<S: Store> Trial<S> {
    fn new(store: S) -> Self {
        Self::with(&SCHEMA, store)
    }

    fn with(schema: &'static Descriptor<'static>, store: S) -> Self {
        Self {
            schema,
            engine: Engine::new(schema, FaultStore::new(store)).unwrap(),
            reference: Reference::new(schema, 1),
            cuts: vec![Cut::Low, Cut::High],
            keys: Vec::new(),
            accepted: 0,
            refused: 0,
        }
    }

    fn span(&mut self, span: &Span) {
        for cut in [&span.lo, &span.hi] {
            if !self.cuts.contains(cut) {
                self.cuts.push(cut.clone());
            }
        }
    }

    fn capture(&mut self, collection: CollectionId, span: Span) -> Ticket {
        self.span(&span);
        let expected = self.reference.begin(collection, span.clone()).unwrap();
        let actual = self
            .engine
            .source_grant(self.reference.grant)
            .begin_page(collection, span)
            .expect("engine captures the committed source head");
        assert_eq!(roundtrip(&actual), expected);
        self.verify();
        actual
    }

    fn cancel(&mut self, ticket: &Ticket) {
        assert_eq!(
            self.engine
                .source_grant(self.reference.grant)
                .cancel_page(ticket),
            self.reference.cancel(ticket)
        );
        self.verify();
    }

    fn send(&mut self, edits: impl IntoIterator<Item = Delta>, commit: Commit) -> ApplyReply {
        let seq = self.reference.resume(CHAT).unwrap().head + 1;
        let mut input = batch(seq, edits);
        if seq.is_multiple_of(3) {
            input.state = SourceState::Advance(Advance {
                expected: self.reference.resume(CHAT).unwrap().tokens.clone(),
                next: vec![seq as u8, 0, 255],
            });
            input.durability = Durability::Relaxed;
        }
        for edit in &input.deltas {
            let rows = match &edit.edit {
                DeltaEdit::Put(row) => std::slice::from_ref(row),
                DeltaEdit::Replace(page) => {
                    self.span(&page.ticket.span);
                    &page.rows
                }
                DeltaEdit::Remove(key) => {
                    self.keys.push(key.clone());
                    continue;
                }
                DeltaEdit::Mark(mark) => {
                    self.span(&mark.span);
                    continue;
                }
            };
            for row in rows {
                let position = self
                    .schema
                    .collection(edit.collection)
                    .unwrap()
                    .position(row)
                    .unwrap();
                self.keys.push(position.key.clone());
                for cut in [Cut::Before(position.clone()), Cut::After(position)] {
                    if !self.cuts.contains(&cut) {
                        self.cuts.push(cut);
                    }
                }
            }
        }
        if matches!(commit, Commit::Busy) {
            self.engine.store().fault.set(Fault::Busy);
        }
        let input = roundtrip(&input);
        let actual = self.engine.source_grant(self.reference.grant).apply(&input);
        let expected = self.reference.apply_with(input, commit);
        assert_eq!(actual, expected, "page schedule at source sequence {seq}");
        self.accepted += usize::from(matches!(actual, ApplyReply::Accepted(_)));
        self.refused += usize::from(matches!(actual, ApplyReply::Refused(_)));
        self.verify();
        actual
    }

    fn apply(&mut self, edits: impl IntoIterator<Item = Delta>) -> Counts {
        let ApplyReply::Accepted(ack) = self.send(edits, Commit::Accept) else {
            panic!("page schedule must accept this batch");
        };
        ack.counts
    }

    fn stale(&mut self, edits: impl IntoIterator<Item = Delta>) {
        assert_eq!(
            self.send(edits, Commit::Accept),
            ApplyReply::Refused(Refusal::StaleTicket)
        );
    }

    fn drain(&mut self) {
        self.engine.reclaim().unwrap();
        self.verify();
    }

    fn reopen(mut self, open: &impl Fn() -> S, close: &impl Fn(S)) -> Self {
        while self.engine.maintain().unwrap() {}
        close(self.engine.into_store().into_inner());
        self.engine = Engine::new(self.schema, FaultStore::new(open())).unwrap();
        self.reference.reopen(self.reference.grant + 1);
        self.verify();
        self
    }

    fn verify(&self) {
        for source in self.schema.sources {
            let actual = self.engine.resume(source.id).unwrap();
            let expected = self.reference.resume(source.id).unwrap();
            assert_eq!(
                (actual.head, &actual.tokens),
                (expected.head, &expected.tokens)
            );
        }
        for collection in self.schema.collections {
            for key in &self.keys {
                let expected = self.reference.lookup(collection.id, key.clone()).unwrap();
                assert_eq!(
                    self.engine.lookup(collection.id, key).unwrap().as_ref(),
                    expected.map(|row| &row.row),
                    "candidate lookup differs for {key:?}"
                );
            }
            for cut in &self.cuts {
                for before in [true, false] {
                    let intervals = &self.reference.state.collections[&collection.id].intervals;
                    let loaded = intervals.iter().any(|span| {
                        let lo = cut_cmp(collection, &span.lo, cut);
                        let hi = cut_cmp(collection, cut, &span.hi);
                        if before {
                            lo.is_lt() && hi.is_le()
                        } else {
                            lo.is_le() && hi.is_lt()
                        }
                    });
                    let expected = if loaded {
                        Coverage::Loaded
                    } else {
                        Coverage::Hole
                    };
                    assert_eq!(
                        self.engine
                            .coverage(collection.id, &all().prefix, cut, before),
                        Ok(expected),
                        "candidate coverage differs at {cut:?}, before={before}"
                    );
                }
            }
        }
        audit_order(self.schema, self.engine.store()).unwrap();
    }
}

fn compare<S: Store>(
    schema: &'static Descriptor<'static>,
    open: impl Fn() -> S,
    close: impl Fn(S),
    variant: u32,
) -> (usize, usize) {
    let mut trial = Trial::with(schema, open());
    let mut server = Server::default();
    let (lo, hi) = split();
    let middle = cut("interior", 2.0);
    trial.apply([
        server.put("moved", 1.0),
        server.put("same", 4.0),
        server.put("tail", 5.0),
        mark(middle, Cut::High, Coverage::Loaded),
    ]);
    let disjoint = trial.capture(MESSAGES, hi.clone());
    trial.apply([
        put("moved", -2.0),
        mark(lo.lo.clone(), lo.hi.clone(), Coverage::Hole),
    ]);
    trial.stale([server.page(disjoint)]);
    server.put("moved", -2.0);
    let refill = trial.capture(MESSAGES, lo.clone());
    trial.apply([server.page(refill)]);
    trial.drain();

    let older = trial.capture(MESSAGES, all());
    trial.apply([put("point", 1.0)]);
    let newer = trial.capture(MESSAGES, all());
    let late = server.put("late\0", 7.0);
    server.put("tail", -3.0);
    let newer = server.page(newer);
    let older = server.page(older);
    trial.stale([newer.clone(), older.clone()]);
    trial.apply([newer]);
    trial.stale([older]);
    assert_eq!(trial.apply([late]).identical, 1);

    let protected = trial.capture(MESSAGES, hi.clone());
    let cancelled = trial.capture(MESSAGES, hi.clone());
    trial.cancel(&cancelled);
    trial.stale([server.page(cancelled)]);
    server.put("absent", 1.0);
    server.put("same", 6.0);
    let changes = [
        put("same", 4.0),
        put("late\0", -1.0),
        delta(DeltaEdit::Remove(key("absent"))),
        server.page(protected.clone()),
    ];
    assert_eq!(
        trial.send(changes.clone(), Commit::Busy),
        ApplyReply::Refused(Refusal::Busy)
    );
    trial.apply(changes);

    let older = trial.capture(MESSAGES, lo);
    trial.apply([put("newer", -4.0)]);
    let later = trial.capture(MESSAGES, hi.clone());
    server.put("traveler", -1.0);
    let from_low = server.page(older);
    server.put("traveler", 1.0);
    let from_high = server.page(later);
    if variant & 1 == 0 {
        trial.apply([from_low, from_high]);
    } else {
        trial.apply([from_high]);
        trial.apply([from_low]);
    }

    let stale = trial.capture(MESSAGES, hi.clone());
    let loaded = mark(hi.lo.clone(), hi.hi.clone(), Coverage::Loaded);
    trial.stale([loaded.clone(), server.page(stale.clone())]);
    if variant & 2 == 0 {
        trial.apply([loaded]);
        trial.stale([server.page(stale)]);
    } else {
        trial.apply([server.page(stale)]);
    }
    let old = trial.capture(MESSAGES, hi.clone());
    trial = trial.reopen(&open, &close);
    let tail = trial.capture(MESSAGES, hi);
    trial.stale([server.page(old)]);
    trial.apply([Server::default().page(tail)]);
    trial.drain();

    assert!(
        trial.accepted >= 11 && trial.refused >= 6,
        "page schedule below acceptance floor"
    );
    close(trial.engine.into_store().into_inner());
    (trial.accepted, trial.refused)
}

/// Every page schedule against the reference with every field inline, then with the text apart;
/// both layouts accept and refuse the same batches on both backends.
pub(super) fn compare_backends() {
    let start = Instant::now();
    for variant in 0..4 {
        let mut counted = None;
        for schema in [&SCHEMA, &APART_SCHEMA] {
            let map = Directories::default();
            let path = Path::new("pages");
            let counts = compare(
                schema,
                || map.open(path, 1).unwrap(),
                |store| map.close(store).unwrap(),
                variant,
            );
            #[cfg(not(target_arch = "wasm32"))]
            {
                use exact_store_sqlite::SqliteDirectory;
                let dir = tempfile::tempdir().unwrap();
                assert_eq!(
                    counts,
                    compare(
                        schema,
                        || SqliteDirectory::open_exclusive(dir.path(), 1).unwrap(),
                        |store| SqliteDirectory.close(store).unwrap(),
                        variant,
                    )
                );
            }
            assert_eq!(*counted.get_or_insert(counts), counts, "the layouts differ");
        }
        let counts = counted.unwrap();
        println!(
            "page schedule {variant}: {} accepted, {} refused per backend and layout",
            counts.0, counts.1
        );
    }
    println!("page comparison elapsed {:?}", start.elapsed());
}

fn map_trial() -> Trial<exact_store_memory::Memory> {
    Trial::new(
        Directories::default()
            .open(Path::new("page seed"), 1)
            .unwrap(),
    )
}

#[test]
fn seeded_disjoint_move_through_a_hole() {
    let mut trial = map_trial();
    let (lo, hi) = split();
    let mut server = Server::default();
    trial.apply([server.put("traveler", 1.0)]);
    let page = server.page(trial.capture(MESSAGES, hi));
    trial.apply([put("traveler", -1.0), mark(lo.lo, lo.hi, Coverage::Hole)]);
    trial.stale([page]);
    assert_eq!(trial.engine.resume(CHAT).unwrap().head, 2);
    assert_eq!(
        trial.engine.lookup(MESSAGES, &key("traveler")).unwrap(),
        None
    );
    println!("StaleTicket: recapture the page and reuse the successor");
}

#[test]
fn seeded_capture_at_the_hole_refills_the_fresh_generation() {
    let mut trial = map_trial();
    trial.apply([put("refill", 1.0)]);
    trial.apply([mark(Cut::Low, Cut::High, Coverage::Hole)]);
    let ticket = trial.capture(MESSAGES, all());
    assert_eq!(ticket.captured_seq, 2);
    let mut server = Server::default();
    server.put("refill", 1.0);
    trial.apply([server.page(ticket)]);
    let collection = SCHEMA.collection(MESSAGES).unwrap();
    let key = exact_collection::storage::primary_key(collection, &key("refill")).unwrap();
    let record = exact_collection::storage::PrimaryRecord::decode(
        &trial.engine.store().get(&key).unwrap().unwrap(),
        None,
    )
    .unwrap();
    assert_eq!(
        record.generation, 1,
        "capture at the hole lost the fresh generation"
    );
    assert_eq!(record.stamp, 2, "refill must be stamped at the capture");
    trial.drain();
}

#[test]
fn seeded_older_page_cannot_undo_the_newer_page() {
    let mut trial = map_trial();
    let mut server = Server::default();
    trial.apply([server.put("omitted", 1.0)]);
    let earlier = server.page(trial.capture(MESSAGES, all()));
    trial.apply([server.put("point", 2.0)]);
    let later = trial.capture(MESSAGES, all());
    server.remove("omitted");
    trial.apply([server.page(later)]);
    trial.stale([earlier]);

    for low_first in [false, true] {
        let mut trial = map_trial();
        let (lo, hi) = split();
        let older = trial.capture(MESSAGES, lo);
        trial.apply([put("point", 2.0)]);
        let newer = trial.capture(MESSAGES, hi);
        let mut server = Server::default();
        server.put("traveler", -1.0);
        let low = server.page(older);
        server.put("traveler", 1.0);
        let high = server.page(newer);
        if low_first {
            trial.apply([low]);
            trial.apply([high]);
        } else {
            trial.apply([high]);
            trial.apply([low]);
        }
        assert_eq!(
            trial.engine.lookup(MESSAGES, &key("traveler")).unwrap(),
            Some(message("traveler", 1.0))
        );
    }
}

#[test]
fn seeded_an_omission_protects_a_key_from_an_older_disjoint_page() {
    let mut trial = map_trial();
    let (lo, hi) = split();
    trial.apply([put("traveler", -1.0)]);
    let mut server = Server::default();
    let older = trial.capture(MESSAGES, hi);
    trial.apply([put("point", -2.0)]);
    let newer = trial.capture(MESSAGES, lo);
    server.put("traveler", 1.0);
    trial.apply([server.page(newer)]);
    trial.apply([server.page(older)]);
    assert_eq!(
        trial.engine.lookup(MESSAGES, &key("traveler")).unwrap(),
        None
    );
}

#[test]
fn seeded_refusals_preserve_ticket_and_remove_history() {
    let mut trial = map_trial();
    let mut server = Server::default();
    let (lo, hi) = split();
    let keeper = trial.capture(MESSAGES, hi);
    let refused = trial.capture(MESSAGES, lo.clone());
    trial.apply([delta(DeltaEdit::Remove(key("committed")))]);

    let edits = [
        delta(DeltaEdit::Remove(key("uncommitted"))),
        mark(lo.lo.clone(), lo.hi.clone(), Coverage::Loaded),
    ];
    assert_eq!(
        trial.send(edits.clone(), Commit::Busy),
        ApplyReply::Refused(Refusal::Busy)
    );
    trial.stale(edits.into_iter().chain([server.page(refused.clone())]));
    trial.apply([server.page(refused)]);
    server.put("committed", 1.0);
    server.put("uncommitted", 1.0);
    trial.apply([server.page(keeper)]);
    assert_eq!(
        trial.engine.lookup(MESSAGES, &key("committed")).unwrap(),
        None
    );
    assert_eq!(
        trial.engine.lookup(MESSAGES, &key("uncommitted")).unwrap(),
        Some(message("uncommitted", 1.0))
    );
}

#[test]
fn several_grants_and_unknown_page_outcomes() {
    for installed in [true, false] {
        let map = Directories::default();
        let path = Path::new("page outcome");
        let open = || map.open(path, 1).unwrap();
        let mut engine = Engine::new(&SCHEMA, FaultStore::new(open())).unwrap();
        let mut begin = |grant, collection| {
            engine
                .source_grant(grant)
                .begin_page(collection, all())
                .unwrap()
        };
        let wrong_grant = begin(1, MESSAGES);
        let ended_other = begin(1, OTHER_MESSAGES);
        let current = begin(2, MESSAGES);
        let partition_peer = begin(3, ARCHIVE);
        let mut server = Server::default();
        server.put("accepted", 1.0);
        let input = batch(1, [server.page(wrong_grant.clone())]);
        assert_eq!(
            engine.source_grant(2).apply(&input),
            ApplyReply::Refused(Refusal::StaleTicket)
        );
        assert_eq!(
            engine.source_grant(2).cancel_page(&wrong_grant),
            Err(Refusal::StaleTicket)
        );
        engine.end_grant(1);
        assert_eq!(
            engine.source_grant(1).apply(&input),
            ApplyReply::Refused(Refusal::StaleTicket)
        );
        assert_eq!(
            engine.source_grant(1).cancel_page(&ended_other),
            Err(Refusal::StaleTicket)
        );

        let page = batch(1, [server.page(current.clone())]);
        engine.store().fault.set(Fault::Unknown(installed));
        assert_eq!(
            engine.source_grant(2).apply(&page),
            ApplyReply::Refused(Refusal::HostFailure)
        );
        assert_eq!(
            engine.source_grant(2).cancel_page(&current),
            Err(Refusal::StaleTicket)
        );
        assert_eq!(
            engine.source_grant(3).cancel_page(&partition_peer),
            Err(Refusal::StaleTicket)
        );
        assert_eq!(
            engine.source_grant(2).apply(&page),
            ApplyReply::Refused(Refusal::LostAuthority)
        );
        assert_eq!(
            engine.source_grant(2).begin_page(MESSAGES, all()),
            Err(Refusal::LostAuthority)
        );
        map.close(engine.into_store().into_inner()).unwrap();

        let mut engine = Engine::new(&SCHEMA, open()).unwrap();
        let head = u64::from(installed);
        assert_eq!(engine.resume(CHAT).unwrap().head, head);
        assert_eq!(
            engine.lookup(MESSAGES, &key("accepted")).unwrap(),
            installed.then(|| message("accepted", 1.0))
        );
        assert_eq!(
            engine.coverage(MESSAGES, &all().prefix, &Cut::Low, false),
            Ok(if installed {
                Coverage::Loaded
            } else {
                Coverage::Hole
            })
        );
        assert_eq!(
            engine.source_grant(4).cancel_page(&current),
            Err(Refusal::StaleTicket)
        );
        let corrected = engine.source_grant(4).begin_page(MESSAGES, all()).unwrap();
        assert!(matches!(
            engine
                .source_grant(4)
                .apply(&batch(head + 1, [server.page(corrected)])),
            ApplyReply::Accepted(_)
        ));
        audit_order(&SCHEMA, engine.store()).unwrap();
    }
}

#[test]
fn opaque_server_position_and_unrelated_stream_traffic_leave_a_ticket_usable() {
    let map = Directories::default();
    let mut engine = Engine::new(&SCHEMA, map.open(Path::new("late page"), 1).unwrap()).unwrap();
    let (lo, _) = split();
    let ticket = engine
        .source_grant(1)
        .begin_page(MESSAGES, lo.clone())
        .unwrap();
    let cancelled = engine.source_grant(1).begin_page(MESSAGES, lo).unwrap();
    for seq in 1..=5 {
        let input = batch(
            seq,
            (0..1_000).map(|i| put(&format!("outside{seq}-{i}"), f64::from(i))),
        );
        assert!(matches!(
            engine.source_grant(0).apply(&input),
            ApplyReply::Accepted(_)
        ));
        #[cfg(debug_assertions)]
        assert_eq!(engine.page_visits(), (0, 0));
    }
    let mut server = Server::default();
    let in_flight = server.put("late", -1.0);
    engine.source_grant(1).cancel_page(&cancelled).unwrap();
    let mut input = batch(6, [server.page(ticket)]);
    input.state = SourceState::Advance(Advance {
        expected: vec![],
        next: vec![5, 0, 255],
    });
    assert!(matches!(
        engine.source_grant(1).apply(&roundtrip(&input)),
        ApplyReply::Accepted(_)
    ));
    let ApplyReply::Accepted(ack) = engine.source_grant(0).apply(&batch(7, [in_flight])) else {
        panic!("the in-flight stream delta must commit");
    };
    assert_eq!(ack.counts.identical, 1);
    assert_eq!(engine.resume(CHAT).unwrap().tokens, [5, 0, 255]);
}

#[test]
fn short_and_empty_pages_remove_the_entire_tail() {
    let mut trial = map_trial();
    trial.apply([put("first", 1.0), put("middle", 2.0), put("tail", 3.0)]);
    let mut server = Server::default();
    server.put("first", 1.0);
    let short = trial.capture(MESSAGES, all());
    assert_eq!(trial.apply([server.page(short)]).removed, 2);
    let empty = trial.capture(MESSAGES, all());
    assert_eq!(trial.apply([Server::default().page(empty)]).removed, 1);
}

#[test]
fn losing_a_posted_reply_fences_the_handle_before_recovery() {
    let mut trial = map_trial();
    let ticket = trial.capture(MESSAGES, all());
    let other = trial.capture(ARCHIVE, all());
    trial.apply([Server::default().page(ticket)]);
    trial.engine.lose_reply();
    assert_eq!(
        trial.engine.source_grant(1).cancel_page(&other),
        Err(Refusal::StaleTicket)
    );
    assert_eq!(
        trial.engine.source_grant(0).apply(&batch(2, [])),
        ApplyReply::Refused(Refusal::LostAuthority)
    );
    assert_eq!(trial.engine.resume(CHAT), Err(Refusal::LostAuthority));
}

#[test]
fn pricing_a_page_leaves_both_tickets_and_the_source_head_unchanged() {
    let mut trial = map_trial();
    let ticket = trial.capture(MESSAGES, all());
    let peer = trial.capture(MESSAGES, all());
    let mut server = Server::default();
    server.put("priced", 1.0);
    let edit = server.page(ticket);
    let input = batch(1, [edit.clone()]);
    let port = trial.engine.source_grant(1);
    assert_eq!(port.fits_packet(&input, 4_096), Ok(true));
    assert_eq!(port.fits_packet(&input, 1), Ok(false));
    trial.verify();
    trial.cancel(&peer);
    assert_eq!(trial.apply([edit]).inserted, 1);
}

#[test]
fn raw_pages_validate_the_bound_collection_span_and_supplied_keys() {
    let mut trial = map_trial();
    let (low, high) = split();
    let ticket = trial.capture(MESSAGES, low);
    let server = Server::default();
    let bad = |ticket, rows| {
        batch(
            1,
            [delta(DeltaEdit::Replace(Page {
                ticket,
                served_position: None,
                rows,
            }))],
        )
    };
    for (input, expected) in [
        (
            bad(
                Ticket {
                    collection: ARCHIVE,
                    ..ticket.clone()
                },
                vec![],
            ),
            Refusal::WrongPage,
        ),
        (
            bad(
                Ticket {
                    span: high,
                    ..ticket.clone()
                },
                vec![],
            ),
            Refusal::StaleTicket,
        ),
        (
            bad(ticket.clone(), vec![message("outside", 1.0)]),
            Refusal::WrongPage,
        ),
        (
            bad(
                ticket.clone(),
                vec![message("repeat", -2.0), message("repeat", -1.0)],
            ),
            Refusal::WrongPage,
        ),
    ] {
        assert_eq!(
            trial.engine.source_grant(1).apply(&input),
            ApplyReply::Refused(expected)
        );
        trial.verify();
    }
    trial.apply([server.page(ticket)]);
}

#[test]
fn a_policy_hole_retires_disjoint_tickets_at_the_same_head() {
    let mut trial = map_trial();
    let (low, high) = split();
    let ticket = trial.capture(MESSAGES, high);
    trial.engine.mark_hole(MESSAGES, &low).unwrap();
    assert_eq!(trial.engine.resume(CHAT).unwrap().head, 0);
    assert_eq!(
        trial.engine.source_grant(1).cancel_page(&ticket),
        Err(Refusal::StaleTicket)
    );
}

fn projected_pages<S: Store>(store: S, close: impl FnOnce(S)) {
    use crate::drive::{ApplyReplyKind, Step};
    let (cases, steps) = crate::generate::descriptor_steps(&MIXED_SCHEMA);
    let mut reference = Reference::new(&MIXED_SCHEMA, 1);
    let mut engine = Engine::new(&MIXED_SCHEMA, store).unwrap();
    let mut compared = 0;
    for step in steps {
        let Step::Apply(mut stream, Commit::Accept, ApplyReplyKind::Accepted) = step else {
            continue;
        };
        let [Delta {
            collection,
            edit: DeltaEdit::Put(original),
        }, Delta {
            edit: DeltaEdit::Put(changed),
            ..
        }] = stream.deltas.as_slice()
        else {
            continue;
        };
        let collection = MIXED_SCHEMA.collection(*collection).unwrap();
        let original = original.clone();
        let old = collection.position(&original).unwrap();
        let updated = collection.position(changed).unwrap();
        let span = Span {
            prefix: old.order[..collection.prefix_len].to_vec(),
            lo: Cut::Before(old.clone()),
            hi: Cut::After(old.clone()),
        };
        let capture = |reference: &mut Reference<'_>, engine: &mut Engine<'_, S>| {
            let expected = reference.begin(collection.id, span.clone()).unwrap();
            let actual = engine
                .source_grant(1)
                .begin_page(collection.id, span.clone())
                .unwrap();
            assert_eq!(actual, expected);
            actual
        };
        let captured = capture(&mut reference, &mut engine);
        let source = stream.source;
        stream.seq = reference.resume(source).unwrap().head + 1;
        let input = roundtrip_with(&MIXED_SCHEMA, &stream);
        assert_eq!(engine.source_grant(1).apply(&input), reference.apply(input));
        for (index, ticket) in [Some(captured), None].into_iter().enumerate() {
            let ticket = ticket.unwrap_or_else(|| capture(&mut reference, &mut engine));
            let reply = Batch {
                source,
                seq: reference.resume(source).unwrap().head + 1,
                state: SourceState::Keep,
                durability: Durability::Strict,
                deltas: vec![Delta {
                    collection: collection.id,
                    edit: DeltaEdit::Replace(Page {
                        ticket,
                        served_position: Some(vec![255, 0, index as u8]),
                        rows: vec![original.clone()],
                    }),
                }],
            };
            let reply = roundtrip_with(&MIXED_SCHEMA, &reply);
            let expected = reference.apply(reply.clone());
            assert!(matches!(expected, ApplyReply::Accepted(_)));
            assert_eq!(engine.source_grant(1).apply(&reply), expected);
            for source in MIXED_SCHEMA.sources {
                assert_eq!(
                    engine.resume(source.id).unwrap(),
                    *reference.resume(source.id).unwrap()
                );
            }
            for key in [&old.key, &updated.key] {
                assert_eq!(
                    engine.lookup(collection.id, key).unwrap().as_ref(),
                    reference
                        .lookup(collection.id, key.clone())
                        .unwrap()
                        .map(|row| &row.row)
                );
            }
            for (cut, before, expected) in [
                (&span.lo, true, Coverage::Hole),
                (&span.lo, false, Coverage::Loaded),
                (&span.hi, true, Coverage::Loaded),
                (&span.hi, false, Coverage::Hole),
            ] {
                assert_eq!(
                    engine.coverage(collection.id, &span.prefix, cut, before),
                    Ok(expected)
                );
            }
            audit_order(&MIXED_SCHEMA, engine.store()).unwrap();
            compared += 1;
        }
    }
    assert_eq!(
        compared,
        2 * cases.fields,
        "accepted projected pages below the descriptor floor"
    );
    println!("{compared} accepted projected pages over both order directions");
    close(engine.into_store());
}

#[test]
fn candidate_pages_cover_every_generated_descriptor_field() {
    let map = Directories::default();
    projected_pages(
        map.open(Path::new("projected pages"), 1).unwrap(),
        |store| map.close(store).unwrap(),
    );
    #[cfg(not(target_arch = "wasm32"))]
    {
        use exact_store_sqlite::SqliteDirectory;
        let dir = tempfile::tempdir().unwrap();
        projected_pages(
            SqliteDirectory::open_exclusive(dir.path(), 1).unwrap(),
            |store| SqliteDirectory.close(store).unwrap(),
        );
    }
}

#[test]
fn a_batch_validates_replacements_against_staged_hole_retirement() {
    for point_between in [false, true] {
        let mut trial = map_trial();
        let ticket = trial.capture(MESSAGES, all());
        assert_eq!(ticket.captured_seq, 0);
        let mut server = Server::default();
        server.put("k", 1.0);
        let page = server.page(ticket);
        let hole = mark(Cut::Low, Cut::High, Coverage::Hole);
        let mut edits = vec![hole.clone()];
        if point_between {
            edits.push(put("k", 1.0));
        }
        edits.push(page.clone());
        trial.stale(edits);
        assert_eq!(trial.engine.resume(CHAT).unwrap().head, 0);
        assert_eq!(trial.engine.lookup(MESSAGES, &key("k")), Ok(None));
        trial.apply([page, hole]);
        assert_eq!(trial.engine.resume(CHAT).unwrap().head, 1);
        assert_eq!(trial.engine.lookup(MESSAGES, &key("k")), Ok(None));
        assert_eq!(
            trial
                .engine
                .coverage(MESSAGES, &all().prefix, &Cut::Low, false),
            Ok(Coverage::Hole)
        );
        trial.drain();
    }
}

#[test]
fn pages_hidden_by_a_sibling_hole_have_no_insertion_count() {
    let mut trial = map_trial();
    let ticket = trial.capture(MESSAGES, all());
    let mut server = Server::default();
    server.put("k", 1.0);
    assert_eq!(
        trial.apply([
            server.page(ticket),
            mark(Cut::Low, Cut::High, Coverage::Hole)
        ]),
        Counts::default()
    );
}

#[test]
fn page_replacement_nested_host_failure_precedes_outer_busy_and_fences() {
    use exact_store_api::{
        Batch as StoreBatch, Range, Refusal as StoreRefusal, Space, Store, Value,
    };
    use std::cell::Cell;

    #[derive(Clone, Copy)]
    enum FaultKind {
        None,
        Busy,
        HostFailure,
    }

    impl FaultKind {
        fn into_error(self, label: &str) -> Result<(), StoreRefusal> {
            match self {
                Self::None => Ok(()),
                Self::Busy => Err(StoreRefusal::Busy),
                Self::HostFailure => Err(StoreRefusal::HostFailure(label.into())),
            }
        }
    }

    struct NestedFaultStore<S> {
        inner: S,
        inner_get_many: Cell<FaultKind>,
        inner_nested_range: Cell<FaultKind>,
        outer_order_range: Cell<FaultKind>,
        corrupt_order_value: Cell<bool>,
        range_depth: Cell<usize>,
    }

    impl<S> NestedFaultStore<S> {
        fn new(inner: S) -> Self {
            Self {
                inner,
                inner_get_many: Cell::new(FaultKind::None),
                inner_nested_range: Cell::new(FaultKind::None),
                outer_order_range: Cell::new(FaultKind::None),
                corrupt_order_value: Cell::new(false),
                range_depth: Cell::new(0),
            }
        }
    }

    impl<S: Store> Store for NestedFaultStore<S> {
        fn opened_durable(&self) -> bool {
            self.inner.opened_durable()
        }

        fn get(&self, key: &[u8]) -> Result<Option<Value>, StoreRefusal> {
            self.inner.get(key)
        }

        fn get_many(&self, keys: &[&[u8]]) -> Result<Vec<Option<Value>>, StoreRefusal> {
            if self.range_depth.get() > 0 {
                self.inner_get_many
                    .get()
                    .into_error("nested primary read")?;
            }
            self.inner.get_many(keys)
        }

        fn range(
            &self,
            range: Range<'_>,
            visit: &mut dyn FnMut(&[u8], &[u8]) -> bool,
        ) -> Result<(), StoreRefusal> {
            let depth = self.range_depth.get();
            if depth > 0 {
                self.inner_nested_range
                    .get()
                    .into_error("nested coverage read")?;
                return self.inner.range(range, visit);
            }
            let is_order_scan = match range.lo {
                exact_store_api::Bound::Included(key) | exact_store_api::Bound::Excluded(key) => {
                    key.starts_with(b"C\x01") && key.get(6) == Some(&2)
                }
                exact_store_api::Bound::Unbounded => false,
            };
            self.range_depth.set(depth + 1);
            let corrupt = is_order_scan && self.corrupt_order_value.get();
            let result = self.inner.range(range, &mut |k, v| {
                if corrupt {
                    visit(k, b"corrupt")
                } else {
                    visit(k, v)
                }
            });
            self.range_depth.set(depth);
            result?;
            if is_order_scan {
                self.outer_order_range
                    .get()
                    .into_error("outer order range")?;
            }
            Ok(())
        }

        fn commit(
            &mut self,
            batch: &StoreBatch,
            durability: exact_store_api::Durability,
        ) -> Result<(), StoreRefusal> {
            self.inner.commit(batch, durability)
        }

        fn maintain(&mut self) -> Result<bool, StoreRefusal> {
            self.inner.maintain()
        }

        fn space(&self) -> Result<Space, StoreRefusal> {
            self.inner.space()
        }
    }

    let cases = [
        (
            "inner primary HostFailure + outer range Busy",
            FaultKind::HostFailure,
            FaultKind::None,
            FaultKind::Busy,
            false,
        ),
        (
            "inner coverage HostFailure + outer range Busy",
            FaultKind::None,
            FaultKind::HostFailure,
            FaultKind::Busy,
            false,
        ),
        (
            "inner primary Busy + outer range HostFailure",
            FaultKind::Busy,
            FaultKind::None,
            FaultKind::HostFailure,
            false,
        ),
        (
            "inner DamagedStore value + outer range HostFailure",
            FaultKind::None,
            FaultKind::None,
            FaultKind::HostFailure,
            true,
        ),
    ];

    for (label, inner_get, inner_range, outer_range, corrupt_value) in cases {
        let map = Directories::default();
        let path = Path::new(label);
        let store = NestedFaultStore::new(map.open(path, 1).unwrap());
        let mut engine = Engine::new(&SCHEMA, store).unwrap();
        assert!(matches!(
            engine.source_grant(1).apply(&batch(
                1,
                [
                    mark(Cut::Low, Cut::High, Coverage::Loaded),
                    put("omitted", 1.0)
                ]
            )),
            ApplyReply::Accepted(_)
        ));
        let ticket = engine.source_grant(1).begin_page(MESSAGES, all()).unwrap();
        let peer = engine.source_grant(2).begin_page(ARCHIVE, all()).unwrap();
        let empty_page = batch(2, [Server::default().page(ticket.clone())]);

        engine.store().inner_get_many.set(inner_get);
        engine.store().inner_nested_range.set(inner_range);
        engine.store().outer_order_range.set(outer_range);
        engine.store().corrupt_order_value.set(corrupt_value);

        assert_eq!(
            engine.source_grant(1).apply(&empty_page),
            ApplyReply::Refused(Refusal::HostFailure),
            "{label}: must surface HostFailure"
        );
        // Handle must be fenced and every partition ticket retired.
        assert_eq!(
            engine.resume(CHAT),
            Err(Refusal::LostAuthority),
            "{label}: resume must see LostAuthority after HostFailure"
        );
        assert_eq!(
            engine.lookup(MESSAGES, &key("omitted")),
            Err(Refusal::LostAuthority),
            "{label}: lookup must see LostAuthority after HostFailure"
        );
        assert_eq!(
            engine.source_grant(1).begin_page(MESSAGES, all()),
            Err(Refusal::LostAuthority),
            "{label}: begin_page must see LostAuthority after HostFailure"
        );
        assert_eq!(
            engine.source_grant(1).apply(&empty_page),
            ApplyReply::Refused(Refusal::LostAuthority),
            "{label}: retry on fenced handle must see LostAuthority"
        );
        assert_eq!(
            engine.source_grant(1).cancel_page(&ticket),
            Err(Refusal::StaleTicket),
            "{label}: ticket must be retired"
        );
        assert_eq!(
            engine.source_grant(2).cancel_page(&peer),
            Err(Refusal::StaleTicket),
            "{label}: peer partition ticket must be retired"
        );
        map.close(engine.into_store().inner).unwrap();

        // Reopening on a clean handle recovers head 1 and lets a fresh page commit.
        let mut reopened = Engine::new(&SCHEMA, map.open(path, 2).unwrap()).unwrap();
        assert_eq!(reopened.resume(CHAT).unwrap().head, 1);
        assert_eq!(
            reopened.lookup(MESSAGES, &key("omitted")).unwrap(),
            Some(message("omitted", 1.0))
        );
        let fresh = reopened
            .source_grant(3)
            .begin_page(MESSAGES, all())
            .unwrap();
        assert!(matches!(
            reopened
                .source_grant(3)
                .apply(&batch(2, [Server::default().page(fresh)])),
            ApplyReply::Accepted(_)
        ));
        assert_eq!(reopened.lookup(MESSAGES, &key("omitted")).unwrap(), None);
        map.close(reopened.into_store()).unwrap();
    }

    // fits_packet shares the same replacement prepare path and must also fence on inner HostFailure.
    let map = Directories::default();
    let path = Path::new("fits_packet nested HostFailure");
    let mut engine =
        Engine::new(&SCHEMA, NestedFaultStore::new(map.open(path, 1).unwrap())).unwrap();
    assert!(matches!(
        engine.source_grant(1).apply(&batch(
            1,
            [
                mark(Cut::Low, Cut::High, Coverage::Loaded),
                put("omitted", 1.0)
            ]
        )),
        ApplyReply::Accepted(_)
    ));
    let ticket = engine.source_grant(1).begin_page(MESSAGES, all()).unwrap();
    let empty_page = batch(2, [Server::default().page(ticket)]);
    engine.store().inner_get_many.set(FaultKind::HostFailure);
    engine.store().outer_order_range.set(FaultKind::Busy);
    assert_eq!(
        engine.source_grant(1).fits_packet(&empty_page, 64 * 1024),
        Err(Refusal::HostFailure)
    );
    assert_eq!(engine.resume(CHAT), Err(Refusal::LostAuthority));
    map.close(engine.into_store().inner).unwrap();
}
