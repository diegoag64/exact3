use super::*;
use crate::queue::{Kind, Queue, Request, Step, Store as QueueStore};
use exact_collection_api::{Delta, DeltaEdit, Resume, Row, SourceState};
use exact_store_api::{Operation, StoreDirectory};
use exact_store_memory::{Directories, Memory};
use std::{cell::Cell, path::Path, time::Instant};

struct Counted {
    store: Memory,
    reads: Cell<usize>,
    commits: usize,
    busy: usize,
    owing: bool,
    maintenance: usize,
}

impl Counted {
    fn new() -> Self {
        Self {
            store: Directories::default().open(Path::new("queue"), 1).unwrap(),
            reads: Cell::new(0),
            commits: 0,
            busy: 0,
            owing: false,
            maintenance: 0,
        }
    }
}

impl Store for Counted {
    fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>, StoreRefusal> {
        self.reads.set(self.reads.get() + 1);
        self.store.get(key)
    }

    fn get_many(&self, keys: &[&[u8]]) -> Result<Vec<Option<Vec<u8>>>, StoreRefusal> {
        self.reads.set(self.reads.get() + keys.len());
        self.store.get_many(keys)
    }

    fn range(
        &self,
        _: Range<'_>,
        _: &mut dyn FnMut(&[u8], &[u8]) -> bool,
    ) -> Result<(), StoreRefusal> {
        panic!("point requests performed a range")
    }

    fn commit(&mut self, batch: &StoreBatch, durability: Durability) -> Result<(), StoreRefusal> {
        if self.busy > 0 && batch_price(batch).unwrap().packet > LIGHT {
            self.busy -= 1;
            self.owing = true;
            return Err(StoreRefusal::Busy);
        }
        self.store.commit(batch, durability)?;
        self.commits += 1;
        Ok(())
    }

    fn maintain(&mut self) -> Result<bool, StoreRefusal> {
        self.owing = false;
        self.maintenance += 1;
        Ok(false)
    }

    fn space(&self) -> Result<Space, StoreRefusal> {
        self.store.space()
    }
}

struct Backend(Counted);

impl QueueStore for Backend {
    type Reply = Answer;

    fn read(&mut self, bytes: &[u8]) -> Answer {
        read(&mut self.0, RESUME, bytes)
    }

    fn barrier(&mut self, _: &[u8]) -> Answer {
        self.0
            .commit(&StoreBatch::new([]).unwrap(), Durability::Strict)
            .unwrap();
        Ok(Vec::new())
    }

    fn apply(&mut self, bytes: &[u8], light_only: bool) -> Applied<Answer> {
        apply(&mut self.0, bytes, light_only, &mut false)
    }

    fn debt(&self, packet: usize) -> u32 {
        u32::from(self.0.owing && !(1..=LIGHT).contains(&packet))
    }

    fn maintain(&mut self) -> bool {
        self.0.maintain().unwrap()
    }
}

fn input(seq: u64, id: u64, bytes: usize) -> Vec<u8> {
    encode(
        &SCHEMA,
        &Batch {
            source: 1,
            seq,
            state: SourceState::Keep,
            durability: exact_collection_api::Durability::Strict,
            deltas: vec![Delta {
                collection: 1,
                edit: DeltaEdit::Put(Row {
                    shape: 1,
                    version: 1,
                    fields: vec![Value::Unsigned(id), Value::Bytes(vec![0; bytes])],
                }),
            }],
        },
    )
    .unwrap()
}

fn send(queue: &mut Queue<Answer>, ticket: u32, kind: Kind, bytes: Vec<u8>) {
    queue.push(Request {
        ticket,
        kind,
        bytes,
    });
}

fn reply<T: exact_collection_api::Record>(step: Step<Answer>, wanted: u32) -> T {
    let Step::Reply(ticket, Ok(bytes)) = step else {
        panic!("expected reply {wanted}: {step:?}")
    };
    assert_eq!(ticket, wanted);
    decode(&SCHEMA, &bytes).unwrap()
}

#[test]
fn retry_rechecks_the_real_head_between_indivisible_engine_applies() {
    for rows in [1000, 8000] {
        let mut store = Counted::new();
        let collection = SCHEMA.collection(1).unwrap();
        let controls = (100..100 + rows).map(|id| {
            let key =
                exact_collection::storage::primary_key(collection, &[Value::Unsigned(id)]).unwrap();
            Operation::Put(key, Vec::new())
        });
        store
            .store
            .commit(&StoreBatch::new(controls).unwrap(), Durability::Strict)
            .unwrap();
        let began = Instant::now();
        store.busy = 1;
        let mut backend = Backend(store);
        let mut queue = Queue::default();
        send(&mut queue, 1, Kind::Apply, input(1, 1, 4200));
        assert_eq!(queue.step(&mut backend), Step::Progress);
        send(&mut queue, 2, Kind::Apply, input(1, 2, 1));
        send(&mut queue, 3, Kind::Read, 1u32.to_be_bytes().into());
        assert_eq!(reply::<Resume>(queue.step(&mut backend), 3).head, 0);
        assert!(matches!(
            reply::<ApplyReply>(queue.step(&mut backend), 2),
            ApplyReply::Accepted(_)
        ));
        assert_eq!(queue.step(&mut backend), Step::Progress);
        assert_eq!(
            reply::<ApplyReply>(queue.step(&mut backend), 1),
            ApplyReply::Repeated(1),
            "retry accepted stale prepared bytes"
        );
        let key =
            exact_collection::storage::primary_key(collection, &[Value::Unsigned(1)]).unwrap();
        assert!(backend.0.store.get(&key).unwrap().is_none());
        assert_eq!(backend.0.commits, 1);
        assert_eq!(backend.0.maintenance, 1);
        // Two reads per real preparation, two per resume, two for the light probe and one
        // head read after a retry reaches a repeated sequence.
        assert_eq!(
            backend.0.reads.get(),
            9,
            "point work exceeded the no-scan bound"
        );
        eprintln!(
            "{rows} retained rows: 9 seeks, 1 commit, 1 maintenance, {:?}",
            began.elapsed()
        );
    }
}

#[test]
fn real_packet_and_record_limits_price_head_and_point_entries() {
    let attempt = |store: &mut Counted, body, light_only| {
        apply(store, &input(1, 1, body), light_only, &mut false)
    };
    let mut sample = Counted::new();
    let Applied::Answer {
        packet: Some(base), ..
    } = attempt(&mut sample, 0, false)
    else {
        panic!("could not price the control point")
    };
    let empty_remaining = LIGHT - base;
    let mut at = Counted::new();
    assert!(
        matches!(
            attempt(&mut at, empty_remaining, true),
            Applied::Answer {
                packet: Some(LIGHT),
                ..
            }
        ),
        "4096-byte packet did not pass the held reply"
    );
    let mut over = Counted::new();
    assert!(
        matches!(
            attempt(&mut over, empty_remaining + 1, true),
            Applied::Deferred
        ),
        "4097-byte packet passed the held reply"
    );
    assert_eq!(over.commits, 0);

    let cap = 1 << 20;
    // A head, a primary and an order edit. The log header is 28 bytes larger and
    // each of the three entry headers is two bytes smaller than in the packet.
    let remaining = cap - (base + 28 - 6);
    let Applied::Answer {
        packet: None,
        reply: Ok(refused),
    } = attempt(&mut over, remaining + 1, false)
    else {
        panic!("1,048,577 log bytes accepted")
    };
    assert_eq!(
        decode::<ApplyReply>(&SCHEMA, &refused).unwrap(),
        ApplyReply::Refused(Refusal::OversizeBatch(Size {
            actual: (cap + 1) as u64,
            limit: cap as u64
        }))
    );
    assert_eq!(over.commits, 0);
    assert!(matches!(
        attempt(&mut over, remaining, false),
        Applied::Answer {
            packet: Some(_),
            ..
        }
    ));
    assert_eq!(over.commits, 1);

    let mut key = Vec::new();
    1u32.write(&mut key).unwrap();
    vec![Value::Unsigned(1)].write(&mut key).unwrap();
    assert_eq!(read(&mut over, LOOKUP, &key).unwrap()[0], 1);
    assert_eq!(APPLY, 2);
}
