//! What a fill costs by its shape (LLP 1172.026.004 §2 and §5), as a reading. A first
//! sync or an import puts the harness's rows, five entries each, into an empty store
//! behind the pool. The worker's queue is taken turn by turn as `drain.rs` takes it: a
//! held reply posted, one call of the worker's own, or the request at the head served,
//! and a commit the store refuses as busy while the module says a commit that is not
//! light waits is served once more behind those calls. The writer posts each batch on
//! the reply to the one before, a call of the worker's own behind that reply where work
//! is in flight, and sends a batch answered `Busy` again on its reply. The last commit
//! is strict and puts the source and outbox entries. The publications counted are the
//! worker's calls' and the freezes commits take, which is all a fill's commit publishes.
//!
//! The clocks are in µs. A call of the worker's own that flushes no file, one that
//! flushes any, a file flush inside a commit (a strict commit's of its log, a pool
//! step's), a row a commit carries, and a window. The first three figures are two
//! phones'; the row's are what a strict batch of 100 rows takes beside its flush on
//! each, and the clocks with no figure for it charge a commit its flushes alone. With
//! the writer alone the turns do not depend on the clock, so one fill is timed on all.
//!
//! Beside the fill a person posts a window of the last 50 rows the fill had posted
//! every 250 ms and a strict one-row edit of the harness every 500 ms, on one clock.
//! Counted: the calls between each arrival and its reply, the one under way among them.
use super::super::even::at;
use super::*;
use exact_store_api::Refusal;
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug)]
struct Clock {
    name: &'static str,
    call: u64,
    flush: u64,
    strict: u64,
    row: u64,
    window: u64,
}

const fn clock(name: &'static str, [call, flush, strict, row, window]: [u64; 5]) -> Clock {
    Clock {
        name,
        call,
        flush,
        strict,
        row,
        window,
    }
}

const CLOCKS: [Clock; 4] = [
    clock("the faster phone", [470, 13_000, 1_000, 0, 1_000]),
    clock("the slower phone", [830, 20_000, 5_000, 0, 2_000]),
    clock("the faster, 30 µs a row", [470, 13_000, 1_000, 30, 1_000]),
    clock("the slower, 80 µs a row", [830, 20_000, 5_000, 80, 2_000]),
];

/// How the writer sends the fill.
#[derive(Clone, Copy, Debug)]
struct Shape {
    name: &'static str,
    /// The rows of a batch, and which batches are strict: every `strict`th, or none.
    batch: u64,
    strict: u64,
    /// Rows in arrival order with scattered keys, where a table sent by its key is not.
    scattered: bool,
    /// The rows of a relaxed batch sent ahead of each batch, or none: a small batch
    /// floats, so the batch behind it finds the logs holding it.
    lead: u64,
    /// The worker's own calls between a reply and the next batch, where work is in flight.
    lag: u64,
    /// The seed: a writer that does not send a batch answered `Busy` again.
    drops: bool,
    /// The seed: a worker that serves no refused commit again, and answers it `Busy`.
    once: bool,
    /// The seed: a worker that serves nothing while it holds a reply.
    holds: bool,
}

const fn shape(name: &'static str, batch: u64, strict: u64) -> Shape {
    Shape {
        name,
        batch,
        strict,
        scattered: false,
        lead: 0,
        lag: 1,
        drops: false,
        once: false,
        holds: false,
    }
}

/// The rows of the largest batch: 4 MiB over a row's five entries, each charged its
/// key, its value and six bytes (LLP 1172.026.004 §2).
const LIMIT: u64 = (4 << 20) / (516 + 5 * 6);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Ask {
    /// The fill's rows from this one, this many, and the last commit.
    Fill(u64, u64),
    Last,
    Edit,
    /// The 50 rows under this one.
    Window(u64),
}

struct Posted {
    ask: Ask,
    batch: Option<(Batch, Durability)>,
    /// The request's bytes (`INTERFACE.md`), none for a read.
    bytes: usize,
    /// The worker's calls and the clock when it was posted.
    calls: u64,
    due: u64,
    /// Whether it was posted behind a commit still in the queue, with which it waits;
    /// and for an edit, besides, whether the logs stood past five sixths of a bound
    /// when it reached the head, where a light commit waits as any does.
    past: Option<bool>,
    /// A commit refused as busy that waits at the head to be served once more.
    tried: bool,
}

enum Turn {
    Call,
    Served,
    Reply(Posted, bool),
    Idle,
}

/// What one fill counted.
#[derive(Clone, Debug, Default)]
struct Count {
    commits: u64,
    strict: u64,
    /// `Busy` replies, and for each batch that met one the time from its first post to
    /// its acceptance, on each clock; and the commits the worker served once more.
    busy: u64,
    waited: Vec<[u64; 4]>,
    tried: u64,
    /// The worker's calls that flushed nothing and that flushed, and their flushes.
    calls: [u64; 2],
    flushes: u64,
    /// The file flushes inside commits.
    inside: u64,
    /// Freezes, flushes published, joins of the newest level and merges between levels,
    /// by the worker's calls; with them the freezes commits took, and those alone.
    kinds: [u64; 4],
    within: u64,
    /// The publications that replaced the oldest run, and their bytes.
    oldest: (u64, u64),
    most: usize,
    /// The most bytes on disk with the live bytes then, and the most on disk over live
    /// bytes, in thousandths, past a quarter of the fill.
    peak: (u64, u64),
    ratio: u64,
    /// Behind the last reply: each clock, the log's extent and maintenance's bytes, the
    /// calls, and bytes on disk over live bytes in thousandths.
    replied: [u64; 4],
    written: (u64, u64),
    made: [u64; 2],
    behind: u64,
    /// The person's windows and edits: the calls ahead of each and its wait in µs, the
    /// windows that did not show the rows posted before them, and the edits that were
    /// posted behind a commit in the queue or reached the head with the logs past five
    /// sixths of a bound.
    windows: Vec<(u64, u64)>,
    edits: Vec<(u64, u64)>,
    unseen: u64,
    past: u64,
    /// The most calls ahead of an edit that was neither, and of a window posted behind
    /// no commit that was still in the queue.
    light: u64,
    alone: u64,
}

struct Sim {
    store: Session,
    rows: u64,
    shape: Shape,
    now: [u64; 4],
    /// The clock the person's arrivals are on.
    person: Option<usize>,
    waiting: VecDeque<Posted>,
    held: Option<(Posted, bool)>,
    calls: u64,
    /// The fill's rows the store accepted, and the runs listed.
    accepted: u64,
    runs: Vec<(u32, u64)>,
    count: Count,
}

fn key(at: u64) -> Vec<u8> {
    match harness(at, 0).swap_remove(0) {
        Operation::Put(key, _) => key,
        Operation::Delete(_) => unreachable!(),
    }
}

fn request(batch: &Batch) -> usize {
    let edit = |(key, value): (&[u8], Option<&[u8]>)| 8 + key.len() + value.map_or(0, <[u8]>::len);
    4 + batch.entries().map(edit).sum::<usize>()
}

impl Sim {
    /// The row the fill's `place`th arrival carries.
    fn row(&self, place: u64) -> u64 {
        match self.shape.scattered {
            true => place * 48_271 % self.rows,
            false => place,
        }
    }

    fn post(&mut self, ask: Ask, batch: Option<(Batch, Durability)>, into: u64, due: u64) {
        let bytes = batch.as_ref().map_or(0, |batch| request(&batch.0));
        self.waiting.push_back(Posted {
            ask,
            batch,
            bytes,
            calls: self.calls - into,
            due,
            past: None,
            tried: false,
        });
    }

    fn spend(&mut self, cost: impl Fn(&Clock) -> u64) {
        for (now, clock) in self.now.iter_mut().zip(&CLOCKS) {
            *now += cost(clock);
        }
    }

    fn disk(&self) -> u64 {
        self.store.names().iter().map(|name| name.0).sum()
    }

    fn live(&self) -> u64 {
        516 * self.accepted
    }

    fn sample(&mut self) {
        let (disk, live) = (self.disk(), self.live());
        if disk > self.count.peak.0 {
            self.count.peak = (disk, live);
        }
        if self.accepted * 4 >= self.rows {
            self.count.ratio = self.count.ratio.max(disk * 1000 / live);
        }
    }

    /// One call of the worker's own, and what it answered.
    fn call(&mut self) -> Result<bool, Refusal> {
        let more = self.store.maintain();
        let call = self.store.trace.as_mut().unwrap().pop().unwrap();
        let flushed = call.flushed();
        self.spend(|clock| [clock.call, clock.flush][usize::from(flushed > 0)]);
        self.calls += 1;
        self.count.calls[usize::from(flushed > 0)] += 1;
        self.count.flushes += flushed;
        if let Some(kind) = "FPJM".find(call.what) {
            self.count.kinds[kind] += 1;
        }
        if call.flushes[0] > 0 {
            let runs = listed(&self.store);
            let oldest = |runs: &[(u32, u64)]| runs.last().copied().unwrap_or((0, 0));
            if oldest(&runs).0 != oldest(&self.runs).0 {
                self.count.oldest.0 += 1;
                self.count.oldest.1 += oldest(&runs).1;
            }
            self.count.most = self.count.most.max(runs.len());
            self.runs = runs;
        }
        self.sample();
        more
    }

    /// One turn of the worker's loop (`pump` and `own` in `session.mjs`), as `drain.rs`
    /// takes it.
    fn turn(&mut self) -> Turn {
        let under = crate::debt::SHARE.1 * self.store.store.written().held
            <= crate::debt::SHARE.0 * exact_store_web::Pace::FULL;
        if let Some(head) = self.waiting.front_mut() {
            head.past.get_or_insert(!under);
        }
        // A held reply is asked of as a commit that is not light, and is posted once it
        // waits for no call more.
        if self.held.is_some() && self.store.debt.state(0) != 1 {
            let (held, good) = self.held.take().unwrap();
            return Turn::Reply(held, good);
        }
        // A commit at the head waits behind a held reply, or to be served once more.
        let head = self.waiting.front();
        let due = head.filter(|head| head.bytes != 0 && (self.held.is_some() || head.tried));
        let asked = due.map_or(0, |due| [due.bytes, 0][usize::from(due.tried)]);
        let (owed, none) = (self.store.debt.state(asked), head.is_none());
        let holds = self.shape.holds && self.held.is_some();
        if owed != 0 && (none || (owed == 1 && due.is_some()) || holds) {
            let _ = self.call();
            return Turn::Call;
        }
        let Some(mut head) = self.waiting.pop_front() else {
            return Turn::Idle;
        };
        let Some((batch, durability)) = &head.batch else {
            let seen = self.window(head.ask);
            self.spend(|clock| clock.window);
            return Turn::Reply(head, seen);
        };
        let rows = match head.ask {
            Ask::Fill(_, rows) => rows,
            _ => 1,
        };
        self.count.past +=
            u64::from(head.ask == Ask::Edit && head.past == Some(true) && !head.tried);
        let (before, was) = (self.store.flushed(), self.store.listed());
        let good = match self.store.commit(batch, *durability) {
            Ok(()) => true,
            Err(Refusal::Busy) => false,
            Err(refusal) => panic!("a commit was refused: {refusal}"),
        };
        let after = self.store.flushed();
        let inside = after[0] + after[1] - before[0] - before[1];
        self.spend(|clock| inside * clock.strict + u64::from(good) * rows * clock.row);
        self.count.inside += inside;
        // A slice the commit ran published: a commit refused at a bound freezes the log,
        // and a fill's commit publishes nothing else.
        if after[0] > before[0] {
            let now = self.store.listed();
            assert!(
                after[0] == before[0] + 1 && now.1 > was.1 && now.0 == was.0,
                "a commit published {was:?} as {now:?}, which is no freeze"
            );
            self.count.kinds[0] += 1;
            self.count.within += 1;
        }
        if good {
            self.count.commits += 1;
            self.count.strict += u64::from(*durability == Durability::Strict);
            if let Ask::Fill(_, rows) = head.ask {
                self.accepted += rows;
            }
        }
        self.sample();
        // Its reply, an acceptance or a refusal, is held while the module says it waits;
        // a refusal is asked of as not light and is served once more behind the calls.
        let owed = self.store.debt.state([0, head.bytes][usize::from(good)]) == 1;
        if !good && owed && !head.tried && !self.shape.once {
            (head.tried, self.count.tried) = (true, self.count.tried + 1);
            self.waiting.push_front(head);
            return Turn::Served;
        }
        head.tried = false;
        if owed && self.held.is_none() {
            self.held = Some((head, good));
            return Turn::Served;
        }
        Turn::Reply(head, good)
    }

    /// A window of 50 rows, and whether it returned the 50 rows posted before it.
    fn window(&mut self, ask: Ask) -> bool {
        let Ask::Window(under) = ask else {
            unreachable!()
        };
        let from = under.saturating_sub(50);
        let (low, mut next, mut seen) = (key(self.row(from)), from, true);
        let range = Range {
            lo: Bound::Included(&low),
            hi: Bound::Unbounded,
            limit: 50,
            reverse: false,
        };
        let owed = self.store.store.written().owes;
        let ranged = self.store.store.range(range, &mut |found, _| {
            seen &= found == key(next);
            next += 1;
            true
        });
        self.store.debt.read(owed, self.store.store.written());
        ranged == Ok(()) && (under < 50 || self.shape.scattered || (seen && next == from + 50))
    }

    /// The person's arrivals that fell due in the turn that began at `began`: `call`
    /// says that turn was a call of the worker's own, which is then counted ahead.
    fn arrive(&mut self, began: u64, call: bool, next: &mut [u64; 2], versions: &mut [u32]) {
        let Some(clock) = self.person else { return };
        let now = self.now[clock];
        loop {
            let which = usize::from(next[1] < next[0]);
            let due = next[which];
            if due > now {
                return;
            }
            let into = u64::from(call && due > began);
            let waiting = |posted: &Posted| match posted.ask {
                Ask::Fill(_, rows) => rows,
                _ => 0,
            };
            let posted = self.accepted + self.waiting.iter().map(waiting).sum::<u64>();
            // A request posted behind a commit still in the queue waits with it.
            let behind = self.waiting.iter().any(|posted| posted.bytes != 0);
            if which == 0 {
                self.post(Ask::Window(posted), None, into, due);
                self.waiting.back_mut().unwrap().past = Some(behind);
            } else if self.accepted > 0 {
                let edit = due / 500_000 - 1;
                let place =
                    ((edit.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 32) * self.accepted) >> 32;
                let at = self.row(place);
                let version = &mut versions[at as usize];
                let batch = edited(at, *version, edit, Edit::Harness, self.rows);
                *version += 1;
                self.post(Ask::Edit, Some((batch, Durability::Strict)), into, due);
                self.waiting.back_mut().unwrap().past = behind.then_some(true);
            }
            next[which] += [250_000, 500_000][which];
        }
    }
}

/// The runs the newer slot lists, newest first: each run's number and length.
fn listed(store: &Session) -> Vec<(u32, u64)> {
    let names = store.names();
    let word = |slot: &[u8], at: usize| u32::from_le_bytes(slot[at..at + 4].try_into().unwrap());
    let long = |slot: &[u8], at: usize| u64::from_le_bytes(slot[at..at + 8].try_into().unwrap());
    let slots = names[..2].iter().filter(|slot| slot.1.len() >= 44);
    let Some((_, slot)) = slots.max_by_key(|slot| long(&slot.1, 16)) else {
        return Vec::new();
    };
    let run = |run: usize| (word(slot, 40 + 16 * run), long(slot, 44 + 16 * run));
    (0..word(slot, 36) as usize).map(run).collect()
}

/// Fills `rows` rows in `shape`, beside a person on the clock `person` where one is
/// given, and rests. Returns what it counted, the store at rest and the calls and the
/// time of the rest; or how the store at rest is not the fill.
fn fill(rows: u64, shape: Shape, person: Option<usize>) -> Result<(Count, Reading, Count), String> {
    let mut store = Session::open(Seed::Sound, Options::default());
    store.sizes = Some(request);
    store.trace = Some(Vec::new());
    let mut sim = Sim {
        store,
        rows,
        shape,
        now: [0; 4],
        person,
        waiting: VecDeque::new(),
        held: None,
        calls: 0,
        accepted: 0,
        runs: Vec::new(),
        count: Count::default(),
    };
    // The next row to post, the calls until it is posted, and the batch under way:
    // when it was first posted and whether it was answered `Busy`.
    let (mut next, mut posting, mut first) = (0, Some(0), ([0; 4], false));
    let (mut arrivals, mut versions) = ([250_000, 500_000], vec![0u32; rows as usize]);
    let (mut batches, mut done, mut turns) = (0u64, false, 0u64);
    loop {
        if posting == Some(0) && !done {
            let (ask, batch) = if next < rows {
                let leads = shape.lead != 0 && batches % 2 == 0;
                let size = [shape.batch, shape.lead][usize::from(leads)].min(rows - next);
                let entries = (next..next + size).flat_map(|place| harness(sim.row(place), 0));
                batches += 1;
                let strict = shape.strict != 0 && batches % shape.strict == 0 && !leads;
                let durability = [Durability::Relaxed, Durability::Strict][usize::from(strict)];
                (
                    Ask::Fill(next, size),
                    (Batch::new(entries).unwrap(), durability),
                )
            } else {
                let edits = arrivals[1] / 500_000 - 1;
                let last = Batch::new(queued(rows + edits.max(1) - 1)).unwrap();
                (Ask::Last, (last, Durability::Strict))
            };
            sim.post(ask, Some(batch), 0, 0);
            (posting, first) = (None, (sim.now, false));
            if let Ask::Fill(_, size) = ask {
                next += size;
            }
        }
        turns += 1;
        assert!(turns < 1 << 28, "the queue did not empty");
        let began = sim.now[person.unwrap_or(0)];
        let turn = sim.turn();
        let call = matches!(turn, Turn::Call);
        match turn {
            Turn::Call => posting = posting.map(|left: u64| left.saturating_sub(1)),
            Turn::Served => {}
            Turn::Reply(posted, good) => match posted.ask {
                Ask::Fill(..) | Ask::Last if !good => {
                    sim.count.busy += 1;
                    assert!(sim.count.busy < 1 << 16, "a commit is refused for ever");
                    first.1 = true;
                    match shape.drops {
                        true => posting = Some(0),
                        false => sim.waiting.push_back(posted),
                    }
                }
                Ask::Fill(..) | Ask::Last => {
                    if first.1 {
                        let waited = std::array::from_fn(|clock| sim.now[clock] - first.0[clock]);
                        sim.count.waited.push(waited);
                    }
                    posting = Some(shape.lag);
                    if posted.ask == Ask::Last {
                        done = true;
                        let pace = sim.store.store.written();
                        sim.count.replied = sim.now;
                        sim.count.written = (pace.added, pace.maintained);
                        sim.count.made = sim.count.calls;
                        sim.count.behind = sim.disk() * 1000 / (sim.live() + 70);
                    }
                }
                Ask::Edit if !good => sim.waiting.push_back(posted),
                Ask::Edit | Ask::Window(_) => {
                    let waited = (
                        sim.calls - posted.calls,
                        sim.now[person.unwrap()] - posted.due,
                    );
                    let window = posted.ask != Ask::Edit;
                    [&mut sim.count.edits, &mut sim.count.windows][usize::from(window)]
                        .push(waited);
                    sim.count.unseen += u64::from(!good);
                    if posted.past == Some(false) {
                        let most = match window {
                            true => &mut sim.count.alone,
                            false => &mut sim.count.light,
                        };
                        *most = (*most).max(waited.0);
                    }
                }
            },
            Turn::Idle if done => break,
            Turn::Idle => posting = Some(0),
        }
        if !done {
            sim.arrive(began, call, &mut arrivals, &mut versions);
        }
    }
    // The rest of a store left alone: the calls the debt owes, then calls until one owes
    // nothing more.
    let (filled, mut alone) = (sim.count.clone(), false);
    let began = sim.now;
    loop {
        alone |= !sim.store.debt.owed();
        let more = sim
            .call()
            .map_err(|refusal| format!("the rest was refused: {refusal}"))?;
        if alone && !more {
            break;
        }
        assert!(sim.calls < 1 << 24, "the store does not rest");
    }
    assert_eq!(sim.store.maintain(), Ok(false), "the rest left work owed");
    let mut rested = sim.count.clone();
    rested.replied = std::array::from_fn(|clock| sim.now[clock] - began[clock]);
    rested.calls = [0, 1].map(|kind| rested.calls[kind] - filled.calls[kind]);
    rested.written.1 = sim.store.store.written().maintained;
    let reading = read(&sim.store);
    if (reading.rows, reading.live) != (5 * rows + 2, 516 * rows + 70) {
        return Err(format!(
            "the fill is short: the store at rest holds {} entries of {} B, and {rows} rows are {} of {} B",
            reading.rows,
            reading.live,
            5 * rows + 2,
            516 * rows + 70
        ));
    }
    Ok((filled, reading, rested))
}

fn seconds(us: u64) -> String {
    format!("{}.{:02}", us / 1_000_000, us % 1_000_000 / 10_000)
}

fn thousandths(ratio: u64) -> String {
    format!("{}.{:03}", ratio / 1000, ratio % 1000)
}

/// One fill's line of the table.
fn line(rows: u64, shape: Shape, (count, reading, rested): &(Count, Reading, Count)) -> String {
    let committed = 516 * rows + 70;
    let per = |bytes: u64| format!("{:.2}", bytes as f64 / committed as f64);
    let times: Vec<String> = (0..4)
        .map(|clock| {
            let (fill, rest) = (count.replied[clock], rested.replied[clock]);
            let most = count.waited.iter().map(|waited| waited[clock]).max();
            let sum: u64 = count.waited.iter().map(|waited| waited[clock]).sum();
            format!(
                "{}: {} s, {} rows a second, behind `Busy` {} s in all and {} s at the most, the rest {} s",
                CLOCKS[clock].name,
                seconds(fill),
                rows * 1_000_000 / fill.max(1),
                seconds(sum),
                seconds(most.unwrap_or(0)),
                seconds(rest)
            )
        })
        .collect();
    format!(
        "{rows} rows, {} ({} rows a batch{}{}, lag {}): {} commits, {} strict, {} flushes inside them; {} `Busy` replies over {} batches, {} commits served once more; \
         log extent {} and maintenance {} B for a byte committed, {} with the rest; calls {} plain and {} flushing with {} flushes; \
         {} freezes, {} of them inside commits, {} flushes published, {} joins, {} merges; the oldest run written {} times, {} B; most runs listed {}; \
         peak {} B on disk over {} B live, at most {} past a quarter, {} behind the last reply, {} at rest in runs {:?} and logs {:?}; \
         the rest made {} plain and {} flushing calls\n    {}",
        shape.name,
        shape.batch,
        [String::new(), format!(", every {}th strict", shape.strict)][usize::from(shape.strict != 0)],
        ["", ", scattered"][usize::from(shape.scattered)],
        shape.lag,
        count.commits,
        count.strict,
        count.inside,
        count.busy,
        count.waited.len(),
        count.tried,
        per(count.written.0),
        per(count.written.1),
        per(rested.written.1),
        count.made[0],
        count.made[1],
        count.flushes,
        count.kinds[0],
        count.within,
        count.kinds[1],
        count.kinds[2],
        count.kinds[3],
        rested.oldest.0,
        rested.oldest.1,
        rested.most,
        rested.peak.0,
        rested.peak.1,
        thousandths(rested.ratio),
        thousandths(count.behind),
        thousandths(reading.ratio()),
        reading.runs,
        reading.logs,
        rested.calls[0],
        rested.calls[1],
        times.join("\n    ")
    )
}

/// The person's line: the calls ahead of each window and each edit, and its wait.
fn beside(count: &Count, clock: usize) -> String {
    let spread = |waits: &[(u64, u64)], part: usize| {
        let mut sorted: Vec<u64> = waits.iter().map(|wait| wait.0).collect();
        sorted.sort_unstable();
        let mut late: Vec<u64> = waits.iter().map(|wait| wait.1).collect();
        late.sort_unstable();
        format!(
            "{} calls and {}.{} ms",
            at(&sorted, part),
            at(&late, part) / 1000,
            at(&late, part) % 1000 / 100
        )
    };
    format!(
        "    a person on {}: {} windows, ahead of one at the 95th percentile {}, at the most {}, {} that did not show the rows posted before; \
         {} edits, at the 95th {}, at the most {}, {} of them behind a commit in the queue or past five sixths of a bound, \
         and at the most {} calls ahead of a window behind no commit and {} ahead of an edit that was neither",
        CLOCKS[clock].name,
        count.windows.len(),
        spread(&count.windows, 95),
        spread(&count.windows, 100),
        count.unseen,
        count.edits.len(),
        spread(&count.edits, 95),
        spread(&count.edits, 100),
        count.past,
        count.alone,
        count.light
    )
}

/// The law a person's requests keep beside a fill: a window shows the rows posted
/// before it and waits for at most one call, unless it was posted behind a commit that
/// waits; and so does an edit, while the logs stand at no more than five sixths of a
/// bound.
fn person_law(count: &Count) -> Result<(), String> {
    let mut failed = Vec::new();
    if count.windows.is_empty() || count.edits.is_empty() {
        failed.push("the person posted nothing".into());
    }
    if count.unseen > 0 {
        let unseen = count.unseen;
        failed.push(format!(
            "{unseen} windows did not show the rows posted before them"
        ));
    }
    if count.alone > 1 {
        let calls = count.alone;
        failed.push(format!(
            "a window behind no commit waited for {calls} calls"
        ));
    }
    if count.light > 1 {
        let calls = count.light;
        failed.push(format!(
            "an edit under five sixths waited for {calls} calls"
        ));
    }
    match failed.is_empty() {
        true => Ok(()),
        false => Err(failed.join("; ")),
    }
}

/// The shapes read: strict batches of 100; relaxed ones with every tenth strict, of 100
/// and of 1,000; relaxed ones of a freeze, of two thirds of the bound on entries, of
/// that bound and of the batch limit, with one strict commit behind the last; and the
/// batch limit's and a freeze's with scattered keys.
fn shapes() -> Vec<Shape> {
    let scattered = |shape: Shape| Shape {
        scattered: true,
        ..shape
    };
    let freeze = shape("relaxed, a freeze", 8_192 / 5, 0);
    let limit = shape("relaxed, the batch limit", LIMIT, 0);
    vec![
        shape("strict", 100, 1),
        Shape {
            lag: 0,
            ..shape("strict, no call between", 100, 1)
        },
        shape("relaxed", 100, 10),
        shape("relaxed", 1_000, 10),
        freeze,
        shape("relaxed, two thirds of the entries", 16_384 / 5, 0),
        shape("relaxed, the bound on entries", (3 * 8_192 - 1) / 5, 0),
        limit,
        scattered(freeze),
        scattered(limit),
    ]
}

fn sizes(variable: &str, default: &str) -> Vec<u64> {
    let stated = std::env::var(variable).unwrap_or_else(|_| default.into());
    stated
        .split(',')
        .map(|size| size.trim().parse().unwrap())
        .collect()
}

/// The fills judged beside each shape of a person: the cases behind the first `alone`
/// are a fill on each of four clocks for each shape, in the order the shapes were named.
fn judged_beside(
    alone: usize,
    people: usize,
    cases: impl Iterator<Item = (usize, bool)>,
) -> Vec<usize> {
    let mut each = vec![0; people];
    for (place, _) in cases.filter(|case| case.1) {
        each[(place - alone) / 4] += 1;
    }
    each
}

/// Every shape of `shapes` at `rows` rows: each fill is whole at rest and its rest is
/// within the space mark. Then a person beside the shapes of `people`, by their place, on
/// each clock: the person's law holds wherever the person posted a window and an edit,
/// which is on one clock at the least beside each of those shapes, counted for each
/// shape. A fill that ends before the person's first edit has nothing for the law to
/// hold. Every failure is returned.
fn fills(rows: u64, shapes: &[Shape], people: &[u64]) -> Vec<String> {
    let mut failed = Vec::new();
    let cases: Vec<(Shape, Option<usize>)> = shapes
        .iter()
        .map(|shape| (*shape, None))
        .chain(
            people
                .iter()
                .flat_map(|place| [0, 1, 2, 3].map(|clock| (shapes[*place as usize], Some(clock)))),
        )
        .collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let lines = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..6 {
            scope.spawn(|| loop {
                let place = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(&(shape, person)) = cases.get(place) else {
                    break;
                };
                let (mut failed, mut judged) = (Vec::new(), false);
                let text = match fill(rows, shape, person) {
                    Err(refusal) => {
                        failed.push(refusal);
                        format!("{rows} rows, {} rows a batch", shape.batch)
                    }
                    Ok(counted) => {
                        let mut text = line(rows, shape, &counted);
                        if let Some(clock) = person {
                            let law = person_law(&counted.0);
                            text = format!(
                                "{text}\n{}\n    the person's law: {law:?}",
                                beside(&counted.0, clock)
                            );
                            judged = !counted.0.windows.is_empty() && !counted.0.edits.is_empty();
                            failed.extend(law.err().filter(|_| judged));
                        }
                        if counted.1.disk * 2 > counted.1.live * 3 {
                            failed.push("the rest is over the space mark".into());
                        }
                        text
                    }
                };
                lines.lock().unwrap().push((place, text, failed, judged));
            });
        }
    });
    let mut lines = lines.into_inner().unwrap();
    lines.sort();
    let judged = judged_beside(
        shapes.len(),
        people.len(),
        lines.iter().map(|line| (line.0, line.3)),
    );
    for (_, text, refusals, _) in lines {
        println!("{text}");
        failed.extend(
            refusals
                .iter()
                .map(|refusal| format!("{text}\n    {refusal}")),
        );
    }
    println!(
        "{rows} rows: the person's law was held to in {judged:?} of 4 fills beside each of the shapes {people:?}"
    );
    let total: usize = judged.iter().sum();
    for (place, _) in people.iter().zip(&judged).filter(|each| *each.1 == 0) {
        let shape = shapes[*place as usize];
        failed.push(format!(
            "{rows} rows: a person posted a window and an edit in 0 of the 4 fills beside shape {place} \
             ({}, {} rows a batch), where the check needs one, and in {total} beside the {} shapes",
            shape.name,
            shape.batch,
            people.len()
        ));
    }
    failed
}

/// Every shape at each size of `EXACT_FILL_ROWS`, and of `EXACT_FILL_BATCHES` relaxed
/// batches of other sizes, with a person beside each shape named in `EXACT_FILL_BESIDE`.
#[test]
#[ignore = "hourly: a fill by its shape at 8,000 rows, and at the sizes of EXACT_FILL_ROWS"]
fn hourly_a_fill_by_its_shape() {
    let mut shapes = shapes();
    for batch in sizes("EXACT_FILL_BATCHES", "400") {
        shapes.push(shape("relaxed", batch, 0));
    }
    let people = sizes("EXACT_FILL_BESIDE", "0,3,4");
    let mut failed = Vec::new();
    for rows in sizes("EXACT_FILL_ROWS", "8000") {
        failed.extend(fills(rows, &shapes, &people));
    }
    assert_eq!(failed, Vec::<String>::new());
}

/// A count of the judged fills in total passes four beside one shape and none beside
/// two; counted for each shape, the two are found. And at 3,700 rows a person beside a
/// fill of one batch posts no edit on any clock, since the fill ends first, while one
/// beside strict batches of ten rows is judged on three clocks: three judged fills are
/// more than the two shapes, and the check refuses the shape of one batch by its place.
#[test]
#[ignore = "hourly: the fill's instrument refuses a shape beside which no person's fill is judged"]
fn hourly_seeded_fill_beside_a_shape_that_posts_nothing_is_refused() {
    let cases = (10..22).map(|place| (place, place < 14));
    assert_eq!(judged_beside(10, 3, cases), [4, 0, 0]);
    let shapes = [
        shape("strict", 10, 1),
        shape("relaxed, one batch", 4_000, 0),
    ];
    let failed = fills(3_700, &shapes, &[0, 1]);
    assert_eq!(
        failed,
        ["3700 rows: a person posted a window and an edit in 0 of the 4 fills beside shape 1 \
          (relaxed, one batch, 4000 rows a batch), where the check needs one, and in 3 beside the 2 shapes"]
    );
}

/// The instrument's own check. A batch at the limit sent behind one of 100 rows, which
/// floats, finds the logs holding it: the store refuses it, the worker serves it once
/// more behind the flush it is charged, and the writer is answered `Busy` not once. A
/// worker that serves no refused commit again answers it `Busy`; the writer sends it
/// again on that reply and the fill is whole at rest. A writer that does not send a
/// refused batch again is refused beside that worker, since its store is short. And a
/// person beside strict batches of 100 keeps the law, where a worker that serves
/// nothing while it holds a reply is refused by a window's wait.
#[test]
#[ignore = "hourly: the fill's instrument refuses a writer that drops a refused batch"]
fn hourly_seeded_writer_that_drops_a_refused_batch_is_refused() {
    let led = Shape {
        lead: 100,
        ..shape("relaxed, the batch limit behind 100 rows", LIMIT, 0)
    };
    let sound = fill(32_000, led, None).unwrap();
    println!("{}", line(32_000, led, &sound));
    assert!(
        sound.0.tried > 0 && sound.0.busy == 0,
        "a batch at the limit was not served once more, or was answered `Busy`"
    );
    let once = Shape { once: true, ..led };
    let answered = fill(32_000, once, None).unwrap();
    println!("{}", line(32_000, once, &answered));
    assert!(
        answered.0.tried == 0 && answered.0.busy > 0,
        "a worker that serves no refused commit again answered no batch `Busy`"
    );
    let drops = Shape {
        drops: true,
        ..once
    };
    let refusal = fill(32_000, drops, None).unwrap_err();
    assert!(refusal.starts_with("the fill is short"), "{refusal}");
    println!("{refusal}");
    let strict = shape("strict", 100, 1);
    let person = fill(64_000, strict, Some(3)).unwrap();
    let text = beside(&person.0, 3);
    println!("{text}");
    assert_eq!(person_law(&person.0), Ok(()), "{text}");
    assert!(
        person.0.windows.len() >= 16 && person.0.edits.len() >= 8,
        "{text}"
    );
    let holds = Shape {
        holds: true,
        ..strict
    };
    let refusal = person_law(&fill(64_000, holds, Some(3)).unwrap().0).unwrap_err();
    assert!(
        refusal.starts_with("a window behind no commit waited for"),
        "{refusal}"
    );
    println!("{refusal}");
}
