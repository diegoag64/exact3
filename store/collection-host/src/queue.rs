use std::collections::VecDeque;

pub(crate) const LIGHT: usize = 4096;
const CAP: usize = 1 << 20;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Read,
    Apply,
    Barrier,
}

pub struct Request {
    pub ticket: u32,
    pub kind: Kind,
    pub bytes: Vec<u8>,
}

#[derive(Debug, PartialEq)]
pub enum Step<R> {
    Idle,
    Progress,
    Reply(u32, R),
}

pub enum Applied<R> {
    Deferred,
    Busy(R),
    Answer { reply: R, packet: Option<usize> },
}

pub trait Store {
    type Reply;

    fn read(&mut self, bytes: &[u8]) -> Self::Reply;
    fn barrier(&mut self, bytes: &[u8]) -> Self::Reply;
    fn apply(&mut self, bytes: &[u8], light_only: bool) -> Applied<Self::Reply>;
    fn debt(&self, packet: usize) -> u32;
    fn maintain(&mut self) -> bool;
}

pub struct Queue<R> {
    reads: VecDeque<Request>,
    writes: VecDeque<Request>,
    held: Option<(u32, R)>,
    retries: VecDeque<Request>,
    paid: usize,
    sized: bool,
    settling: bool,
}

impl<R> Default for Queue<R> {
    fn default() -> Self {
        Self {
            reads: VecDeque::new(),
            writes: VecDeque::new(),
            held: None,
            retries: VecDeque::new(),
            paid: 0,
            sized: false,
            settling: false,
        }
    }
}

impl<R> Queue<R> {
    pub fn push(&mut self, request: Request) {
        self.settling = false;
        match request.kind {
            Kind::Read | Kind::Barrier => self.reads.push_back(request),
            Kind::Apply => self.writes.push_back(request),
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn finish_held(&mut self) -> Option<(u32, R)> {
        self.held.take()
    }

    pub fn settle(&mut self) {
        self.settling = true;
    }

    pub fn step(&mut self, store: &mut impl Store<Reply = R>) -> Step<R> {
        if let Some(request) = self.reads.pop_front() {
            let reply = match request.kind {
                Kind::Read => store.read(&request.bytes),
                Kind::Barrier => store.barrier(&request.bytes),
                Kind::Apply => unreachable!("writes use their own queue"),
            };
            return Step::Reply(request.ticket, reply);
        }

        let debt = store.debt(0);
        if debt != 1 {
            if let Some((ticket, reply)) = self.held.take() {
                return Step::Reply(ticket, reply);
            }
            if self.paid != 0 {
                let request = self
                    .retries
                    .pop_front()
                    .expect("maintenance paid for a retry");
                self.paid -= 1;
                let attempt = store.apply(&request.bytes, false);
                return self.answer(store, request, attempt, true);
            }
        }

        let light_only = debt == 1 || !self.retries.is_empty();
        if let Some(next) = self.writes.front() {
            if !light_only || (!self.sized && store.debt(LIGHT) != 1) {
                let attempt = store.apply(&next.bytes, light_only);
                if matches!(attempt, Applied::Deferred) {
                    self.sized = true;
                } else {
                    let request = self.writes.pop_front().expect("the apply just run");
                    self.sized = false;
                    return self.answer(store, request, attempt, false);
                }
            }
        }

        if debt != 0 || !self.retries.is_empty() || self.settling {
            let more = store.maintain();
            self.settling &= more;
            self.paid = self.retries.len();
            return Step::Progress;
        }
        Step::Idle
    }

    fn answer(
        &mut self,
        store: &impl Store<Reply = R>,
        request: Request,
        attempt: Applied<R>,
        retried: bool,
    ) -> Step<R> {
        match attempt {
            Applied::Busy(_) if !retried && store.debt(0) == 1 => {
                self.retries.push_back(request);
                Step::Progress
            }
            Applied::Answer {
                reply,
                packet: Some(bytes),
            } if self.held.is_none() && store.debt(bytes) == 1 => {
                self.held = Some((request.ticket, reply));
                Step::Progress
            }
            Applied::Busy(reply) | Applied::Answer { reply, .. } => {
                Step::Reply(request.ticket, reply)
            }
            Applied::Deferred => unreachable!("an admitted apply must answer"),
        }
    }
}

#[derive(Debug)]
pub struct Price {
    pub packet: usize,
    pub record: usize,
}

#[derive(Debug)]
pub struct Over {
    pub actual: usize,
    pub limit: usize,
}

/// The caller gives one length pair per distinct inner edit.
pub fn price(entries: impl IntoIterator<Item = (usize, usize)>) -> Result<Price, Over> {
    let (count, bytes) = entries
        .into_iter()
        .fold((0, 0), |(count, bytes), (key, value)| {
            (count + 1, bytes + key + value)
        });
    let record = 32 + 6 * count + bytes;
    if record > CAP {
        return Err(Over {
            actual: record,
            limit: CAP,
        });
    }
    Ok(Price {
        packet: 4 + 8 * count + bytes,
        record,
    })
}
