use crate::{drive::*, fixture::*, reference::Commit};
use exact_collection_api::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Missing {
    None,
    Batch,
    Edits(EditKind),
    Edges(EdgeKind),
}

pub fn schedule(missing: Missing) -> Drive {
    let mut run = Drive::new();
    if missing == Missing::Batch {
        let batch = batch(
            1,
            [loaded(), delta(DeltaEdit::Put(message("refused", 0.0)))],
        );
        run.run([
            Step::Apply(batch.clone(), Commit::Abort, ApplyReplyKind::Aborted),
            Step::Apply(batch, Commit::Busy, ApplyReplyKind::Busy),
        ]);
        return run;
    }
    for kind in EditKind::ALL {
        if missing != Missing::Edits(kind) {
            let mut edits = edit_case(kind);
            run.observed.batches += edits.observed.batches;
            run.observed.edits[kind as usize] += edits.observed.edits[kind as usize];
            edits.step(Step::Close);
        }
    }

    for kind in EdgeKind::ALL {
        if missing != Missing::Edges(kind) {
            let edges = edge_case(kind);
            run.observed.batches += edges.observed.batches;
            for side in 0..2 {
                run.observed.edges[side][kind as usize] +=
                    edges.observed.edges[side][kind as usize];
            }
        }
    }
    run
}

fn loaded() -> Delta {
    delta(DeltaEdit::Mark(Mark {
        span: all(),
        coverage: Coverage::Loaded,
    }))
}

fn edit_case(kind: EditKind) -> Drive {
    let mut run = Drive::new();
    let a = message("a", 0.0);
    let b = message("b\0", 0.0);
    let initial = if kind == EditKind::Insert {
        vec![loaded()]
    } else {
        vec![
            loaded(),
            delta(DeltaEdit::Put(a.clone())),
            delta(DeltaEdit::Put(b.clone())),
        ]
    };
    run.run([apply(1, initial), Step::Open(demand(Anchor::Start))]);
    run.run(present());
    let edit = match kind {
        EditKind::Insert => DeltaEdit::Put(a),
        EditKind::Delete => DeltaEdit::Remove(key("b\0")),
        EditKind::Move => DeltaEdit::Put(message("a", 4.0)),
        EditKind::Update => {
            let mut changed = Message::from_row(a);
            changed.text.push('\0');
            DeltaEdit::Put(changed.row())
        }
    };
    run.step(apply(2, [delta(edit)]));
    run.run(present());
    run.step(Step::Current);
    run
}

fn edge_case(kind: EdgeKind) -> Drive {
    let mut run = Drive::new();
    match kind {
        EdgeKind::Hole => {
            run.step(Step::Open(demand(Anchor::Start)));
            run.run(present());
        }
        EdgeKind::Loading => {
            run.step(Step::Begin(MESSAGES, all()));
            run.step(Step::Open(demand(Anchor::End)));
            run.run(present());
            run.step(Step::Cancel);
        }
        EdgeKind::End => {
            run.run([apply(1, [loaded()]), Step::Open(demand(Anchor::Start))]);
            run.run(present());
        }
        EdgeKind::Loaded | EdgeKind::Filling => {
            run.step(apply(
                1,
                std::iter::once(loaded()).chain(
                    (0..132).map(|n| delta(DeltaEdit::Put(message(&n.to_string(), f64::from(n))))),
                ),
            ));
            for (anchor, velocity) in [(Anchor::Start, 8.0), (Anchor::End, -8.0)] {
                let mut demand = demand(anchor);
                demand.velocity_rows_per_second = velocity;
                run.step(Step::Open(demand));
                run.step(Step::Publish([kind == EdgeKind::Filling; 2]));
                run.run([Step::Deliver, Step::Close]);
            }
        }
    }
    run
}

pub fn descriptor_cases() -> usize {
    let mut run = Drive::new();
    let (count, steps) = descriptor_steps();
    run.run(steps);
    count
}

pub fn descriptor_steps() -> (usize, Vec<Step>) {
    let mut steps = Vec::new();
    let mut count = 0;
    for &Source {
        id: source,
        collections,
    } in SCHEMA.sources
    {
        let mut head = 0;
        let mut tokens = vec![];
        for &id in collections {
            let Collection {
                id: _,
                holding,
                shape,
                version,
                fields,
                primary,
                order,
                prefix_len,
            } = SCHEMA.collection(id).unwrap();
            match holding {
                Holding::Windowed => {}
                Holding::Resident | Holding::Scoped => panic!("fixture needs a windowed holding"),
            }
            let row = Message {
                id: "field\0".into(),
                thread: "room\0".into(),
                sent_at: 2.0,
                from: "a".into(),
                text: "b".into(),
            }
            .row();
            assert_eq!(
                (row.shape, row.version, row.fields.len()),
                (*shape, *version, fields.len())
            );
            assert_eq!(order.len(), 2);
            assert_eq!(*prefix_len, 1);
            for (
                slot,
                Field {
                    number,
                    scalar,
                    nullable,
                },
            ) in fields.iter().enumerate()
            {
                let mut changed = row.clone();
                changed.fields[slot] = match (scalar, nullable) {
                    (_, true) => Value::Null,
                    (Scalar::Unsigned, false) => Value::Unsigned(256),
                    (Scalar::Signed, false) => Value::Signed(-1024),
                    (Scalar::Number, false) => Value::Number(-10.0),
                    (Scalar::Boolean, false) => Value::Boolean(true),
                    (Scalar::Text, false) => Value::Text(format!("field {number}\0é")),
                    (Scalar::Bytes, false) => Value::Bytes(vec![0, 255, 1]),
                };
                let extract = |row: &Row| {
                    primary
                        .iter()
                        .map(|field| {
                            let index = fields.iter().position(|f| f.number == *field).unwrap();
                            row.fields[index].clone()
                        })
                        .collect::<Key>()
                };
                head += 1;
                let next = vec![(head & 255) as u8, 0, 255];
                let batch = Batch {
                    source,
                    seq: head,
                    state: SourceState::Advance(Advance {
                        expected: tokens,
                        next: next.clone(),
                    }),
                    durability: Durability::Relaxed,
                    deltas: vec![
                        Delta {
                            collection: id,
                            edit: DeltaEdit::Put(row.clone()),
                        },
                        Delta {
                            collection: id,
                            edit: DeltaEdit::Put(changed.clone()),
                        },
                    ],
                };
                tokens = next;
                for (commit, outcome) in [
                    (Commit::Abort, ApplyReplyKind::Aborted),
                    (Commit::Busy, ApplyReplyKind::Busy),
                    (Commit::Accept, ApplyReplyKind::Accepted),
                    (Commit::Accept, ApplyReplyKind::Repeated),
                ] {
                    steps.push(Step::Apply(batch.clone(), commit, outcome));
                }
                steps.push(Step::Resume(
                    source,
                    Resume {
                        head,
                        tokens: tokens.clone(),
                    },
                ));
                steps.push(Step::Lookup(id, extract(&changed), Some(changed.clone())));
                head += 1;
                steps.push(Step::Apply(
                    Batch {
                        source,
                        seq: head,
                        state: SourceState::Keep,
                        durability: Durability::Strict,
                        deltas: vec![Delta {
                            collection: id,
                            edit: DeltaEdit::Remove(extract(&changed)),
                        }],
                    },
                    Commit::Accept,
                    ApplyReplyKind::Accepted,
                ));
                steps.push(Step::Lookup(id, extract(&changed), None));
                count += 1;
            }
        }
    }
    (count, steps)
}

pub fn tied() -> (ReferenceFixture, Demand) {
    let mut reference = crate::reference::Reference::new(&SCHEMA, 1);
    let batch = roundtrip(&batch(
        1,
        [
            loaded(),
            delta(DeltaEdit::Put(message("a\0", 1.0))),
            delta(DeltaEdit::Put(message("a", 1.0))),
        ],
    ));
    assert!(
        matches!(reference.apply(batch), ApplyReply::Accepted(_)),
        "accepted batches below floor 1"
    );
    (reference, roundtrip(&demand(Anchor::Start)))
}

type ReferenceFixture = crate::reference::Reference<'static>;
