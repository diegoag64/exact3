use exact_collection_host::queue::{Applied, Kind, Queue, Request, Step, Store};

#[derive(Default)]
struct Trace {
    head: u32,
    owing: bool,
    above_share: bool,
    busy: u32,
    retry: bool,
    reads: usize,
}

impl Store for Trace {
    type Reply = u32;

    fn read(&mut self, _: &[u8]) -> u32 {
        self.reads += 1;
        self.head
    }

    fn barrier(&mut self, _: &[u8]) -> u32 {
        self.head
    }

    fn apply(&mut self, bytes: &[u8], light_only: bool) -> Applied<u32> {
        if light_only && bytes.len() > 4096 {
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
        u32::from(self.owing && (self.above_share || !(1..=4096).contains(&packet)))
    }

    fn maintain(&mut self) -> bool {
        self.owing = false;
        false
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
    post(&mut queue, 1, Kind::Apply, 4097);
    assert_eq!(queue.step(&mut store), Step::Progress);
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
        "retry accepted stale prepared bytes"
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
