include!("../../web-host/src/session.rs");

use crate::{
    queue::{Applied, Kind, Queue, Request, Step, LIGHT},
    source::{self, APPLY, LOOKUP, RESUME},
};
use exact_store_api::{Batch, Range, Space};

const RAW_GET: u8 = 3;
const RAW_STRICT: u8 = 4;
const RAW_RELAXED: u8 = 5;
const BARRIER: u8 = 6;

#[derive(Default)]
struct Reply {
    result: Option<Result<Option<Vec<u8>>, Refusal>>,
    preparation: Option<Refusal>,
}

impl Reply {
    fn new(result: Result<Option<Vec<u8>>, Refusal>) -> Self {
        Self {
            result: Some(result),
            preparation: None,
        }
    }

    fn source(result: source::Answer) -> Self {
        Self::new(
            result
                .map(Some)
                .map_err(|reason| Refusal::HostFailure(reason.into())),
        )
    }
}

struct Backend {
    raw: Box<Session>,
    uncertain: bool,
    refresh: bool,
    preparation: Option<Refusal>,
}

impl Backend {
    fn commit_batch(
        &mut self,
        batch: &Batch,
        durability: Durability,
        bytes: usize,
    ) -> Result<(), Refusal> {
        let store = self.raw.store.as_mut().ok_or_else(closed)?;
        let outcome = store.commit(batch, durability);
        match outcome {
            Ok(()) => {
                self.raw
                    .debt
                    .charge(store.written(), self.raw.pool.held(), bytes);
                self.raw.serve(true, |_| Ok(()));
                self.record_step();
            }
            Err(Refusal::Busy) => self.raw.debt.refuse(
                store.written(),
                self.raw.pool.held(),
                share(batch, &self.raw.options),
            ),
            Err(_) => {}
        }
        self.refresh |= outcome.is_err();
        outcome
    }

    fn record_step(&mut self) {
        if let Err(error) = std::mem::replace(&mut self.raw.served, Ok(false)) {
            self.preparation = Some(error);
            self.refresh = true;
        }
    }

    fn finish(&mut self, mut reply: Reply) -> Reply {
        reply.preparation = self.preparation.take();
        reply
    }
}

struct Carrier<'a>(&'a mut Backend);

impl Store for Carrier<'_> {
    fn get(&self, key: &[u8]) -> Result<Option<Value>, Refusal> {
        self.0.raw.store()?.get(key)
    }

    fn get_many(&self, keys: &[&[u8]]) -> Result<Vec<Option<Value>>, Refusal> {
        self.0.raw.store()?.get_many(keys)
    }

    fn range(
        &self,
        range: Range<'_>,
        visit: &mut dyn FnMut(&[u8], &[u8]) -> bool,
    ) -> Result<(), Refusal> {
        self.0.raw.store()?.range(range, visit)
    }

    fn commit(&mut self, batch: &Batch, durability: Durability) -> Result<(), Refusal> {
        let priced = source::batch_price(batch).map_err(|_| Refusal::BatchOutOfBounds)?;
        self.0.commit_batch(batch, durability, priced.packet)
    }

    fn maintain(&mut self) -> Result<bool, Refusal> {
        unreachable!("the queue serves maintenance")
    }

    fn space(&self) -> Result<Space, Refusal> {
        self.0.raw.store()?.space()
    }
}

impl crate::queue::Store for Backend {
    type Reply = Reply;

    fn read(&mut self, request: &[u8]) -> Reply {
        let (op, bytes) = request.split_first().expect("request opcode");
        let reply = if *op == RAW_GET {
            Reply::new(self.raw.store().and_then(|store| store.get(bytes)))
        } else {
            Reply::source(source::read(&mut Carrier(self), *op, bytes))
        };
        self.finish(reply)
    }

    fn barrier(&mut self, bytes: &[u8]) -> Reply {
        let (op, packet) = bytes.split_first().expect("barrier opcode");
        let result = if *op == BARRIER && packet == [0; 4] {
            let batch = Batch::new([]).expect("empty batch");
            self.commit_batch(&batch, Durability::Strict, packet.len())
        } else {
            Err(invalid())
        };
        self.finish(Reply::new(result.map(|()| None)))
    }

    fn apply(&mut self, request: &[u8], light_only: bool) -> Applied<Reply> {
        let (op, bytes) = request.split_first().expect("apply opcode");
        if *op == APPLY {
            let mut uncertain = self.uncertain;
            let result = source::apply(&mut Carrier(self), bytes, light_only, &mut uncertain);
            self.uncertain = uncertain;
            return match result {
                Applied::Deferred => Applied::Deferred,
                Applied::Busy(reply) => Applied::Busy(Reply::source(reply)),
                Applied::Answer { reply, packet } => Applied::Answer {
                    reply: self.finish(Reply::source(reply)),
                    packet,
                },
            };
        }

        if light_only && bytes.len() > LIGHT {
            return Applied::Deferred;
        }
        let durability = if *op == RAW_STRICT {
            Durability::Strict
        } else {
            Durability::Relaxed
        };
        let result = Packet::new(bytes)
            .batch()
            .and_then(|batch| self.commit_batch(&batch, durability, bytes.len()));
        let busy = result == Err(Refusal::Busy);
        let packet = result.is_ok().then_some(bytes.len());
        let reply = self.finish(Reply::new(result.map(|()| None)));
        if busy {
            Applied::Busy(reply)
        } else {
            Applied::Answer { reply, packet }
        }
    }

    fn debt(&self, bytes: usize) -> u32 {
        self.raw.debt.state(bytes)
    }

    fn maintain(&mut self) -> bool {
        let status = maintain(&mut self.raw);
        let more = self.raw.fields[0] != 0;
        self.record_step();
        self.refresh |= status != 0;
        status == 0 && more && self.preparation.is_none()
    }
}

pub struct Combined {
    backend: Backend,
    queue: Queue<Reply>,
    reply: Reply,
    ticket: u32,
}

#[no_mangle]
pub extern "C" fn collection_new() -> Box<Combined> {
    Box::new(Combined {
        backend: Backend {
            raw: session_new(),
            uncertain: false,
            refresh: false,
            preparation: None,
        },
        queue: Queue::default(),
        reply: Reply::default(),
        ticket: 0,
    })
}

#[no_mangle]
pub extern "C" fn collection_drop(_: Box<Combined>) {}

#[no_mangle]
pub extern "C" fn collection_raw(session: &mut Combined) -> &mut Session {
    &mut session.backend.raw
}

#[no_mangle]
pub extern "C" fn collection_push(session: &mut Combined, ticket: u32) -> u32 {
    let raw = &mut session.backend.raw;
    let kind = match raw.input.first().copied() {
        Some(RESUME | LOOKUP | RAW_GET) => Kind::Read,
        Some(APPLY | RAW_STRICT | RAW_RELAXED) => Kind::Apply,
        Some(BARRIER) => Kind::Barrier,
        _ => return raw.status(Err(invalid())),
    };
    session.queue.push(Request {
        ticket,
        kind,
        bytes: std::mem::take(&mut raw.input),
    });
    0
}

#[no_mangle]
pub extern "C" fn collection_settle(session: &mut Combined) {
    session.queue.settle();
}

#[no_mangle]
pub extern "C" fn collection_step(session: &mut Combined) -> u32 {
    if std::mem::take(&mut session.backend.refresh) {
        return 3;
    }
    match session.queue.step(&mut session.backend) {
        Step::Idle => 0,
        Step::Progress => 1,
        Step::Reply(ticket, reply) => {
            session.reply = reply;
            session.ticket = ticket;
            2
        }
    }
}

#[no_mangle]
pub extern "C" fn collection_closing(session: &mut Combined) -> u32 {
    let Some((ticket, reply)) = session.queue.finish_held() else {
        return 0;
    };
    session.reply = reply;
    session.ticket = ticket;
    1
}

#[no_mangle]
pub extern "C" fn collection_ticket(session: &Combined) -> u32 {
    session.ticket
}

#[no_mangle]
pub extern "C" fn collection_result(session: &mut Combined) -> u32 {
    let result = session.reply.result.as_ref().expect("queued reply");
    match result {
        Ok(value) => {
            let (ptr, len) = value
                .as_ref()
                .map_or((0, 0), |bytes| (bytes.as_ptr() as u64, bytes.len() as u64));
            session.backend.raw.report(Ok([ptr, len, 0]))
        }
        Err(error) => session.backend.raw.status(Err(error.clone())),
    }
}

#[no_mangle]
pub extern "C" fn collection_preparation(session: &mut Combined) -> u32 {
    let result = session.reply.preparation.take().map_or(Ok(()), Err);
    session.backend.raw.status(result)
}
