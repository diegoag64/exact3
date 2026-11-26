use exact_collection_host::queue::{Applied, Kind, Queue, Request, Step, Store, LIGHT};

#[derive(Default)]
struct Trace {
    head: u32,
    owing: bool,
    above_share: bool,
    busy: u32,
    retry: bool,
    reads: usize,
    barrier_busy: usize,
    barriers: usize,
    maintenance: usize,
    reclaim_due: usize,
}

impl Store for Trace {
    type Reply = u32;

    fn read(&mut self, _: &[u8]) -> u32 {
        self.reads += 1;
        self.head
    }

    fn barrier(&mut self, _: &[u8]) -> Result<u32, u32> {
        self.barriers += 1;
        if self.barrier_busy == 0 {
            Ok(self.head)
        } else {
            self.barrier_busy -= 1;
            self.owing = true;
            Err(u32::MAX)
        }
    }

    fn apply(&mut self, bytes: &[u8], light_only: bool) -> Applied<u32> {
        if light_only && bytes.len() > LIGHT {
            return Applied::Deferred;
        }
        if !light_only && self.busy > 0 {
            self.busy -= 1;
            self.retry = true;
            self.owing = true;
            return Applied::Busy(u32::MAX);
        }
        if !light_only && self.retry && self.head > 0 {
            return Applied::Answer {
                reply: 0,
                packet: None,
            };
        }
        self.head += 1;
        self.owing = true;
        Applied::Answer {
            reply: self.head,
            packet: Some(bytes.len()),
        }
    }

    fn debt(&self, packet: usize) -> u32 {
        u32::from(self.owing && (self.above_share || !(1..=LIGHT).contains(&packet)))
    }

    fn maintain(&mut self) -> Option<bool> {
        self.maintenance += 1;
        self.owing = false;
        Some(false)
    }

    fn reclaim(&mut self) -> Option<bool> {
        self.reclaim_due = self.reclaim_due.checked_sub(1)?;
        Some(true)
    }
}

#[test]
fn busy_barrier_gets_one_maintenance_and_one_retry() {
    for busy in [1, 2] {
        let mut queue = Queue::default();
        let mut store = Trace {
            barrier_busy: busy,
            owing: true,
            ..Trace::default()
        };
        post(&mut queue, 1, Kind::Barrier, 4);
        assert_eq!(
            queue.step(&mut store),
            Step::Progress,
            "barrier returned its first Busy"
        );
        assert_eq!((store.barriers, store.maintenance), (1, 0));
        assert_eq!(queue.step(&mut store), Step::Progress);
        assert_eq!((store.barriers, store.maintenance), (1, 1));
        assert_eq!(
            queue.step(&mut store),
            Step::Reply(1, if busy == 1 { 0 } else { u32::MAX })
        );
        assert_eq!((store.barriers, store.maintenance), (2, 1));
    }
}

#[test]
fn sustained_reads_leave_room_for_debt() {
    for reads in [16, 128] {
        let mut queue = Queue::default();
        let mut store = Trace::default();
        post(&mut queue, 1, Kind::Apply, 4097);
        assert_eq!(queue.step(&mut store), Step::Progress);
        for ticket in 2..2 + reads {
            post(&mut queue, ticket, Kind::Read, 0);
        }
        let began = std::time::Instant::now();
        for ticket in 2..10 {
            assert_eq!(queue.step(&mut store), Step::Reply(ticket, 1));
        }
        assert_eq!(
            queue.step(&mut store),
            Step::Progress,
            "reads starved debt past eight replies"
        );
        assert_eq!((store.reads, store.maintenance), (8, 1));
        assert_eq!(queue.step(&mut store), Step::Reply(1, 1));
        for ticket in 10..2 + reads {
            assert_eq!(queue.step(&mut store), Step::Reply(ticket, 1));
        }
        assert_eq!(store.reads, reads as usize);
        eprintln!(
            "{reads} reads, 1 maintenance, 1 held reply, {:?}",
            began.elapsed()
        );
    }
}

fn post(queue: &mut Queue<u32>, ticket: u32, kind: Kind, bytes: usize) {
    queue.push(Request {
        ticket,
        kind,
        bytes: vec![0; bytes],
    });
}

#[test]
fn read_passes_waiting_write_and_held_reply() {
    let mut queue = Queue::default();
    let mut store = Trace {
        owing: true,
        ..Trace::default()
    };
    post(&mut queue, 1, Kind::Apply, 4097);
    post(&mut queue, 2, Kind::Read, 0);
    assert_eq!(
        queue.step(&mut store),
        Step::Reply(2, 0),
        "read waited behind a heavy write"
    );
    while store.head == 0 {
        assert_eq!(queue.step(&mut store), Step::Progress);
    }
    post(&mut queue, 3, Kind::Read, 0);
    assert_eq!(
        queue.step(&mut store),
        Step::Reply(3, 1),
        "read waited behind a held reply"
    );
}

#[test]
fn light_passes_bulk_at_the_exact_packet_bound() {
    let mut queue = Queue::default();
    let mut store = Trace::default();
    post(&mut queue, 1, Kind::Apply, 4098);
    assert_eq!(
        queue.step(&mut store),
        Step::Progress,
        "4097-byte packet passed the held reply"
    );
    post(&mut queue, 2, Kind::Apply, 4096);
    assert_eq!(
        queue.step(&mut store),
        Step::Reply(2, 2),
        "4096-byte packet did not pass the held reply"
    );
    post(&mut queue, 3, Kind::Apply, 4097);
    queue.step(&mut store);
    assert_eq!(store.head, 2, "4097-byte packet passed the held reply");
}

#[test]
fn barrier_passes_above_the_share() {
    let mut queue = Queue::default();
    let mut store = Trace {
        above_share: true,
        ..Trace::default()
    };
    post(&mut queue, 1, Kind::Apply, 4097);
    assert_eq!(queue.step(&mut store), Step::Progress);
    post(&mut queue, 2, Kind::Apply, 4096);
    post(&mut queue, 3, Kind::Barrier, 4);
    assert_eq!(
        queue.step(&mut store),
        Step::Reply(3, 1),
        "strict barrier waited above five sixths"
    );
}

#[test]
fn busy_retry_reads_the_head_again() {
    let mut queue = Queue::default();
    let mut store = Trace {
        busy: 1,
        ..Trace::default()
    };
    post(&mut queue, 1, Kind::Apply, 4097);
    assert_eq!(queue.step(&mut store), Step::Progress);
    post(&mut queue, 2, Kind::Read, 0);
    post(&mut queue, 3, Kind::Apply, 4096);
    assert_eq!(
        queue.step(&mut store),
        Step::Reply(2, 0),
        "read waited behind the Busy retry"
    );
    assert_eq!(queue.step(&mut store), Step::Reply(3, 1));
    assert_eq!(queue.step(&mut store), Step::Progress);
    assert_eq!(
        queue.step(&mut store),
        Step::Reply(1, 0),
        "retry reused the first attempt"
    );
    assert_eq!(store.head, 1);
}

#[test]
fn second_busy_is_returned() {
    let mut queue = Queue::default();
    let mut store = Trace {
        busy: 2,
        ..Trace::default()
    };
    post(&mut queue, 1, Kind::Apply, 4097);
    assert_eq!(queue.step(&mut store), Step::Progress);
    assert_eq!(queue.step(&mut store), Step::Progress);
    assert_eq!(queue.step(&mut store), Step::Reply(1, u32::MAX));
    assert_eq!(store.head, 0);
}

#[test]
fn cap_prices_distinct_log_entries_before_commit() {
    use exact_collection_host::queue::price;
    let cap = 1 << 20;
    assert_eq!(price([(10, cap - 48)]).unwrap().record, cap);
    let over = price([(10, cap - 47)]).expect_err("1,048,577 log bytes accepted");
    assert_eq!((over.actual, over.limit), (cap + 1, cap));
}

#[test]
fn blocked_requests_are_not_visited_by_a_read() {
    for waiting in [1000, 8000] {
        let mut queue = Queue::default();
        let mut store = Trace {
            owing: true,
            ..Trace::default()
        };
        for id in 0..waiting {
            post(&mut queue, id, Kind::Apply, 4097);
        }
        let began = std::time::Instant::now();
        post(&mut queue, waiting, Kind::Read, 0);
        assert_eq!(queue.step(&mut store), Step::Reply(waiting, 0));
        assert_eq!(store.reads, 1, "a read visited retained requests");
        eprintln!("{waiting} queued: 1 read, {:?}", began.elapsed());
    }
}

#[test]
fn reclaim_runs_between_reads_and_never_ahead_of_one_waiting() {
    for slices in [2, 16] {
        let mut queue = Queue::default();
        let mut store = Trace {
            reclaim_due: slices,
            ..Trace::default()
        };
        let began = std::time::Instant::now();
        for count in 0..slices {
            post(&mut queue, count as u32, Kind::Read, 0);
            assert_eq!(
                queue.step(&mut store),
                Step::Reply(count as u32, 0),
                "reclaim overtook a waiting read"
            );
            assert_eq!(queue.step(&mut store), Step::Progress);
        }
        assert_eq!(queue.step(&mut store), Step::Idle);
        assert_eq!((store.reclaim_due, store.reads), (0, slices));
        eprintln!("{slices} reclaim slices and reads, {:?}", began.elapsed());
    }
}
