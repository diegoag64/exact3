use crate::{
    consumer::Consumer,
    fixture::*,
    reference::{Commit, Reference},
};
use exact_collection_api::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditKind {
    Insert,
    Delete,
    Move,
    Update,
}

impl EditKind {
    pub const ALL: [Self; 4] = [Self::Insert, Self::Delete, Self::Move, Self::Update];
    fn of(edit: &Edit) -> Self {
        match edit {
            Edit::Insert(Insert { index: _, row: _ }) => Self::Insert,
            Edit::Delete(Delete {
                index: _,
                identity: _,
            }) => Self::Delete,
            Edit::Move(Move {
                from: _,
                to: _,
                at: _,
            }) => Self::Move,
            Edit::Update(Update { index: _, row: _ }) => Self::Update,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdgeKind {
    Loaded,
    Filling,
    Loading,
    Hole,
    End,
}

impl EdgeKind {
    pub const ALL: [Self; 5] = [
        Self::Loaded,
        Self::Filling,
        Self::Loading,
        Self::Hole,
        Self::End,
    ];
    fn of(edge: &Edge) -> Self {
        let Edge { state, cut: _ } = edge;
        match state {
            EdgeState::Loaded => Self::Loaded,
            EdgeState::Filling => Self::Filling,
            EdgeState::Loading => Self::Loading,
            EdgeState::Hole => Self::Hole,
            EdgeState::End => Self::End,
        }
    }
}

#[derive(Debug, Default)]
pub struct Observed {
    pub batches: usize,
    pub edits: [usize; 4],
    pub edges: [[usize; 5]; 2],
}

impl Observed {
    fn receipt(&mut self, receipt: &Receipt) {
        if let Changes::Edit(edits) = &receipt.changes {
            for edit in edits {
                self.edits[EditKind::of(edit) as usize] += 1;
            }
        }
        for (side, edge) in [&receipt.low, &receipt.high].into_iter().enumerate() {
            self.edges[side][EdgeKind::of(edge) as usize] += 1;
        }
    }

    pub fn floors(&self) -> Result<(), Vec<String>> {
        let mut missing = Vec::new();
        if self.batches < 1 {
            missing.push("accepted batches below floor 1".into());
        }
        for kind in EditKind::ALL {
            if self.edits[kind as usize] < 1 {
                missing.push(format!("{kind:?} receipt edits below floor 1"));
            }
        }
        for kind in EdgeKind::ALL {
            for (index, side) in ["low", "high"].into_iter().enumerate() {
                if self.edges[index][kind as usize] < 1 {
                    missing.push(format!("{side} {kind:?} edges below floor 1"));
                }
            }
        }
        if missing.is_empty() {
            Ok(())
        } else {
            Err(missing)
        }
    }
}

pub enum Step {
    Apply(Batch, Commit, ApplyReplyKind),
    Resume(SourceId, Resume),
    Lookup(CollectionId, Key, Option<Row>),
    Begin(CollectionId, Span),
    Cancel,
    Open(Demand),
    Move(Demand),
    Current,
    Publish([bool; 2]),
    Deliver,
    Close,
}

#[derive(Clone, Copy, Debug)]
pub enum ApplyReplyKind {
    Accepted,
    Repeated,
    Aborted,
    Busy,
}

struct Lease {
    id: u64,
    generation: u64,
    demand: Demand,
    presented: Consumer,
    selection: Option<(CollectionId, Key)>,
    outstanding: Option<Receipt>,
}

pub struct Drive {
    pub reference: Reference<'static>,
    pub observed: Observed,
    lease: Option<Lease>,
    last_lease: u64,
    ticket: Option<Ticket>,
}

impl Drive {
    pub fn new() -> Self {
        Self {
            reference: Reference::new(&SCHEMA, 1),
            observed: Observed::default(),
            lease: None,
            last_lease: 0,
            ticket: None,
        }
    }

    pub fn run(&mut self, steps: impl IntoIterator<Item = Step>) {
        for step in steps {
            self.step(step);
        }
    }

    pub fn step(&mut self, step: Step) {
        match step {
            Step::Apply(batch, commit, expected) => {
                let original = self.reference.state.clone();
                let response = roundtrip(&self.reference.apply_with(roundtrip(&batch), commit));
                match (response, expected) {
                    (ApplyReply::Accepted(ack), ApplyReplyKind::Accepted) => {
                        self.observed.batches += 1;
                        assert_eq!(ack.seq, batch.seq);
                        assert_eq!(ack.durability, batch.durability);
                    }
                    (ApplyReply::Repeated(head), ApplyReplyKind::Repeated) => {
                        assert_eq!(head, original.heads[&batch.source].head);
                        assert_eq!(self.reference.state, original);
                    }
                    (ApplyReply::Refused(Refusal::Aborted), ApplyReplyKind::Aborted)
                    | (ApplyReply::Refused(Refusal::Busy), ApplyReplyKind::Busy) => {
                        assert_eq!(self.reference.state, original);
                    }
                    (reply, expected) => {
                        panic!("source replied {reply:?} for expected {expected:?}")
                    }
                }
                let committed = self.reference.resume(batch.source).unwrap();
                assert_eq!(roundtrip(committed), *committed);
                for c in SCHEMA.collections {
                    for (key, (row, _)) in &self.reference.state.collections[&c.id].live {
                        assert_eq!(
                            self.reference.lookup(c.id, key.0.clone()).unwrap(),
                            Some(row)
                        );
                    }
                }
            }
            Step::Resume(source, expected) => {
                assert_eq!(roundtrip(self.reference.resume(source).unwrap()), expected)
            }
            Step::Lookup(collection, key, expected) => {
                let actual = self
                    .reference
                    .lookup(collection, key)
                    .unwrap()
                    .map(|p| p.row.clone());
                assert_eq!(actual, expected);
                if let Some(actual) = actual {
                    assert_eq!(Message::from_row(actual.clone()).row(), actual);
                }
            }
            Step::Begin(collection, span) => {
                self.ticket = Some(roundtrip(&self.reference.begin(collection, span).unwrap()))
            }
            Step::Cancel => self.reference.cancel(&self.ticket.take().unwrap()).unwrap(),
            Step::Open(demand) => self.open(demand).unwrap(),
            Step::Move(demand) => {
                let lease = self.lease.as_mut().unwrap();
                lease.generation += 1;
                lease.demand = roundtrip(&demand);
            }
            Step::Current => {
                let lease = self.lease.as_ref().unwrap();
                assert!(lease.outstanding.is_none());
                let ready = lease.presented.answer().expect("presented run");
                let cold = self.reference.window(&lease.demand, [false; 2]).unwrap();
                assert_eq!((&ready.rows, &ready.anchor), (&cold.rows, &cold.anchor));
            }
            Step::Publish(filling) => self.publish(filling),
            Step::Deliver => self.deliver(),
            Step::Close => {
                assert!(self.lease.take().is_some());
            }
        }
    }

    fn open(&mut self, demand: Demand) -> Result<(), Refusal> {
        if self.lease.is_some() {
            return Err(Refusal::LeaseExists);
        }
        self.last_lease += 1;
        self.lease = Some(Lease {
            id: self.last_lease,
            generation: 1,
            demand: roundtrip(&demand),
            presented: Consumer::default(),
            selection: None,
            outstanding: None,
        });
        Ok(())
    }

    fn publish(&mut self, filling: [bool; 2]) {
        let lease = self.lease.as_mut().unwrap();
        if lease.outstanding.is_some() {
            return;
        }
        let answer = self.reference.window(&lease.demand, filling).unwrap();
        let selection = (lease.demand.collection, lease.demand.prefix.clone());
        let recognized = lease
            .presented
            .answer()
            .filter(|_| lease.selection.as_ref() == Some(&selection));
        if recognized.is_some_and(|prior| {
            (&prior.rows, &prior.anchor, &prior.low, &prior.high)
                == (&answer.rows, &answer.anchor, &answer.low, &answer.high)
        }) {
            return;
        }
        let base = lease.presented.base();
        let view = (lease.id, lease.generation, base);
        let receipt = roundtrip(
            &self
                .reference
                .delivery(&lease.demand, &answer, recognized, view),
        );
        let mut consumer = lease.presented.clone();
        consumer
            .apply(
                receipt.clone(),
                self.reference.grant,
                lease.id,
                lease.generation,
            )
            .unwrap();
        let mut cold = Consumer::default();
        let cold_answer = self.reference.window(&lease.demand, filling).unwrap();
        let cold_receipt = self.reference.delivery(
            &lease.demand,
            &cold_answer,
            None,
            (lease.id, lease.generation, 0),
        );
        cold.apply(
            roundtrip(&cold_receipt),
            self.reference.grant,
            lease.id,
            lease.generation,
        )
        .unwrap();
        assert_eq!(consumer.answer(), cold.answer());
        assert_eq!(consumer.answer(), Some(&answer));
        lease.outstanding = Some(receipt);
    }

    fn deliver(&mut self) {
        let lease = self.lease.as_mut().unwrap();
        let Some(receipt) = lease.outstanding.take() else {
            return;
        };
        let before = lease.presented.clone();
        let apply = lease.presented.apply(
            receipt.clone(),
            self.reference.grant,
            lease.id,
            lease.generation,
        );
        if receipt.generation != lease.generation {
            assert_eq!(apply, Err("receipt is superseded"));
            assert_eq!(lease.presented, before);
        } else {
            apply.unwrap();
            self.observed.receipt(&receipt);
            lease.selection = Some((receipt.collection, receipt.prefix));
        }
    }
}

pub fn apply(seq: u64, edits: impl IntoIterator<Item = Delta>) -> Step {
    Step::Apply(batch(seq, edits), Commit::Accept, ApplyReplyKind::Accepted)
}

pub fn present() -> [Step; 2] {
    [Step::Publish([false; 2]), Step::Deliver]
}

#[test]
fn superseded_credit_reversal_and_close_keep_the_presented_base() {
    let mut run = Drive::new();
    let initial = batch(
        1,
        [
            delta(DeltaEdit::Mark(Mark {
                span: all(),
                coverage: Coverage::Loaded,
            })),
            delta(DeltaEdit::Put(message("x\0", 1.0))),
            delta(DeltaEdit::Put(message("y", 2.0))),
        ],
    );
    run.run([
        Step::Apply(initial, Commit::Accept, ApplyReplyKind::Accepted),
        Step::Open(demand(Anchor::Start)),
    ]);
    assert_eq!(run.open(demand(Anchor::Start)), Err(Refusal::LeaseExists));
    run.run(present());
    let original = run.lease.as_ref().unwrap().presented.clone();
    let mut end = demand(Anchor::End);
    end.velocity_rows_per_second = -100.0;
    run.step(Step::Move(end.clone()));
    run.step(Step::Publish([false; 2]));
    let obsolete = run.lease.as_ref().unwrap().outstanding.clone().unwrap();
    run.step(apply(2, [delta(DeltaEdit::Remove(key("y")))]));
    let mut start = demand(Anchor::Start);
    start.velocity_rows_per_second = 100.0;
    run.step(Step::Move(start.clone()));
    run.step(Step::Publish([false; 2]));
    assert_eq!(
        run.lease.as_ref().unwrap().outstanding,
        Some(obsolete.clone())
    );
    run.step(Step::Deliver);
    assert_eq!(run.lease.as_ref().unwrap().presented, original);
    run.run(present());
    let presented = &run.lease.as_ref().unwrap().presented;
    assert_eq!(presented.base(), original.base() + 1);
    assert_eq!(
        presented.answer().unwrap().rows[0].at.identity.key,
        key("x\0")
    );
    run.step(Step::Current);

    run.step(Step::Publish([false; 2]));
    assert!(run.lease.as_ref().unwrap().outstanding.is_none());
    run.step(Step::Close);
    run.step(Step::Open(start));
    let active = run.lease.as_mut().unwrap();
    assert_eq!(
        active
            .presented
            .apply(obsolete, run.reference.grant, active.id, active.generation),
        Err("receipt is superseded")
    );
    run.run(present());
    assert_eq!(run.lease.as_ref().unwrap().presented.base(), 1);
}

#[test]
fn a_consumer_rejects_the_wrong_base_then_accepts_one_cold_repair() {
    let (reference, demand) = crate::generate::tied();
    let answer = reference.window(&demand, [false; 2]).unwrap();
    let mut consumer = Consumer::default();
    let missing = reference.receipt(&demand, &answer, Some(&answer), 1);
    assert_eq!(
        consumer.apply(roundtrip(&missing), 1, 1, 1),
        Err("receipt base differs")
    );
    assert_eq!(consumer, Consumer::default());
    let repair = reference.receipt(&demand, &answer, None, consumer.base());
    consumer.apply(roundtrip(&repair), 1, 1, 1).unwrap();
    assert_eq!(consumer.answer(), Some(&answer));
}
