use std::collections::VecDeque;

pub const LIGHT: usize = 4096;
const CAP: usize = 1 << 20;
const READS_BEFORE_SERVICE: u8 = 8;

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
    MaintenanceRefused,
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
    /// An error is a Busy reply that may be tried once more.
    fn barrier(&mut self, bytes: &[u8]) -> Result<Self::Reply, Self::Reply>;
    fn apply(&mut self, bytes: &[u8], light_only: bool) -> Applied<Self::Reply>;
    fn debt(&self, packet: usize) -> u32;
    /// None means the call or its pool step was refused.
    fn maintain(&mut self) -> Option<bool>;
    /// One bulk slice. None means idle, false means refused.
    fn reclaim(&mut self) -> Option<bool>;
}

pub struct Queue<R> {
    reads: VecDeque<Request>,
    barriers: VecDeque<Request>,
    barrier_retry: Option<(Request, bool)>,
    writes: VecDeque<Request>,
    held: Option<(u32, R)>,
    retries: VecDeque<Request>,
    paid: usize,
    sized: bool,
    settling: bool,
    stopped: bool,
    closing: bool,
    read_run: u8,
}

impl<R> Default for Queue<R> {
    fn default() -> Self {
        Self {
            reads: VecDeque::new(),
            barriers: VecDeque::new(),
            barrier_retry: None,
            writes: VecDeque::new(),
            held: None,
            retries: VecDeque::new(),
            paid: 0,
            sized: false,
            settling: false,
            stopped: false,
            closing: false,
            read_run: 0,
        }
    }
}

impl<R> Queue<R> {
    pub fn push(&mut self, request: Request) {
        self.settling = false;
        self.stopped = false;
        match request.kind {
            Kind::Barrier => self.barriers.push_back(request),
            Kind::Read => self.reads.push_back(request),
            Kind::Apply => self.writes.push_back(request),
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn held_mut(&mut self) -> Option<&mut (u32, R)> {
        self.held.as_mut()
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn close(&mut self) {
        self.closing = true;
        self.settling = false;
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn end_source(&mut self) {
        self.reads.clear();
        self.writes.clear();
        self.retries.clear();
        self.held = None;
        self.paid = 0;
        self.sized = false;
        self.read_run = 0;
    }

    pub fn settle(&mut self) {
        self.stopped = false;
        self.settling = true;
    }

    pub fn step(&mut self, store: &mut impl Store<Reply = R>) -> Step<R> {
        if let Some((request, serviced)) = self.barrier_retry.take() {
            if !serviced {
                self.barrier_retry = Some((request, true));
                return self.maintain(store);
            }
            let reply = store.barrier(&request.bytes).unwrap_or_else(|busy| busy);
            return Step::Reply(request.ticket, reply);
        }
        if let Some(request) = self.barriers.pop_front() {
            return match store.barrier(&request.bytes) {
                Err(_) if store.debt(0) == 1 => {
                    self.barrier_retry = Some((request, false));
                    Step::Progress
                }
                Ok(reply) | Err(reply) => Step::Reply(request.ticket, reply),
            };
        }

        let debt = if self.stopped { 0 } else { store.debt(0) };
        let waiting = self.held.is_some() || !self.retries.is_empty();
        let needs_step = debt == 1 || (!self.retries.is_empty() && self.paid == 0);
        if waiting && self.read_run == READS_BEFORE_SERVICE && needs_step && !self.closing {
            return self.maintain(store);
        }
        if self.closing || !waiting || self.read_run < READS_BEFORE_SERVICE {
            if let Some(request) = self.reads.pop_front() {
                self.read_run = if waiting { self.read_run + 1 } else { 0 };
                return Step::Reply(request.ticket, store.read(&request.bytes));
            }
        }
        self.read_run = 0;
        if debt != 1 || self.closing {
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

        let light_only = !self.closing && (debt == 1 || !self.retries.is_empty());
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

        if !self.closing && !self.stopped && debt != 1 && self.retries.is_empty() {
            if let Some(accepted) = store.reclaim() {
                self.stopped = !accepted;
                return if accepted {
                    Step::Progress
                } else {
                    Step::MaintenanceRefused
                };
            }
        }
        if (debt != 0 && !self.closing) || !self.retries.is_empty() || self.settling {
            return self.maintain(store);
        }
        Step::Idle
    }

    fn maintain(&mut self, store: &mut impl Store<Reply = R>) -> Step<R> {
        let more = store.maintain();
        self.settling &= more == Some(true);
        self.paid = self.retries.len();
        self.stopped = more.is_none();
        if !self.stopped && store.debt(0) == 1 {
            self.read_run = 0;
        }
        if self.stopped {
            Step::MaintenanceRefused
        } else {
            Step::Progress
        }
    }

    fn answer(
        &mut self,
        store: &impl Store<Reply = R>,
        request: Request,
        attempt: Applied<R>,
        retried: bool,
    ) -> Step<R> {
        match attempt {
            Applied::Busy(_) if !retried && !self.stopped && store.debt(0) == 1 => {
                self.retries.push_back(request);
                Step::Progress
            }
            Applied::Answer {
                reply,
                packet: Some(bytes),
            } if self.held.is_none()
                && !self.stopped
                && !self.closing
                && store.debt(bytes) == 1 =>
            {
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
