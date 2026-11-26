//! A drop at the worker's pace (LLP 1172.026.004.001 §2, U4), as a reading with a law.
//! A store of the harness's rows, five entries each, is filled behind the pool in
//! relaxed batches at the batch limit and rests. Its last tenth is then deleted, every
//! entry of each row, in the shape a caller chooses: the rows of a commit, which
//! commits are strict, and whether each is posted on the reply to the one before, with
//! the calls of the worker's own that fall between that reply and the next commit
//! where work is in flight, or all at once. A commit of 18 rows or fewer is light: its
//! request is at most 4,096 bytes (`INTERFACE.md`).
//!
//! The worker's queue is taken turn by turn as `drain.rs` takes it, over the real store
//! and the real debt: a held reply posted, one call of the worker's own, or the request
//! at the head served; a commit the store refuses as busy while the module says a
//! commit that is not light waits is served once more behind those calls, and one
//! answered `Busy` is sent again on that reply.
//!
//! Beside some shapes a person posts a window of 50 rows every 250 ms, by turns of the
//! rows kept and at the first deleted key, and a strict one-row edit of a row kept
//! every 500 ms, on one clock. The clocks are in µs, two
//! phones': a call of the worker's own that flushes no file, one that flushes any, a
//! file flush inside a commit, a window, a row of a commit, accepted or refused, and a
//! file call of a window that reads through deletes. The window due with an edit is
//! posted behind it and begins at the first deleted key, inside the span being dropped:
//! it is charged the file calls it makes. Without a person the turns do not depend on
//! the clock, so one drop is timed on all.
//!
//! Counted: the bytes the worker's calls and the slices inside commits wrote; each
//! publication that left the oldest run another length, which wrote that run whole;
//! the calls and the time to the last reply and to rest; each commit's wait for its
//! reply, in calls and in the bytes maintenance wrote meanwhile; each commit's charge,
//! at the charge for a byte it was accepted at; the shortest the oldest run was; the
//! bytes in files over live bytes; the commits served once more and the `Busy` replies;
//! and the calls, the commits of the drop served and the time each of the person's
//! requests waited.
use super::super::even::at;
use super::*;
use exact_store_api::Refusal;
use std::collections::VecDeque;

/// A call that flushes nothing, one that flushes, a flush inside a commit, a window, and
/// a row of a commit the store accepts and of one it refuses: a commit is one call into
/// the module, which decodes its entries and applies them where it accepts them, and the
/// worker takes no request while it runs. The slower phone read three commits at the
/// limit, 51,200 rows, at 1,215 to 1,233 ms accepted, their seven flushes in it, and the
/// two it refused first, 31,782 rows, at 288 to 298 ms. No commit's own time is read on
/// the faster phone: its rows are the slower's by the fill's rows on the two clocks, 30
/// to 80 (`fill.rs`). Last, a file call of a window at the first deleted key, which
/// reads through the deletes: the slower phone's took 58 to 81 ms at the median over
/// 1,266 to 1,656 reads and 117 to 163 ms at the most over 2,000 to 2,977, and the
/// faster's is that by the two clocks' windows. The last clock is the seed: a commit
/// charged its flushes alone.
const CLOCKS: [(&str, [u64; 7]); 3] = [
    ("the faster phone", [470, 13_000, 1_000, 1_000, 9, 3, 25]),
    ("the slower phone", [830, 20_000, 5_000, 2_000, 23, 9, 50]),
    (
        "the slower phone with a commit charged its flushes alone",
        [830, 20_000, 5_000, 2_000, 0, 0, 50],
    ),
];

/// The rows of the largest batch of deletes: 4 MiB over a row's five keys, 176 bytes,
/// each charged six bytes more; and of the largest batch of rows, which the fill sends.
const LIMIT: u64 = (4 << 20) / (176 + 5 * 6);
const FILLS: u64 = (4 << 20) / (516 + 5 * 6);

/// The bytes of the bounds an entry is charged where entries are the larger share of
/// their bound: the bound on records over the bound on entries (`INTERFACE.md`).
const ENTRY: u64 = 128;

/// The bytes of log whose charge may stand unpaid behind a reply, at the most: the
/// float's cap (`debt.rs`), a fifteenth of the room two thirds of a bound leaves.
const FLOATED: u64 = 69_904;

/// The seeds: a worker that is not the rule.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pace {
    Worker,
    /// A worker that makes every call the module asks for before it serves a request,
    /// so that the merge behind a freeze of deletes is done before the next commit.
    CallsFirst,
    /// The design, which no worker has: a commit at the head behind a held reply is
    /// written once the logs hold nothing, so that it is in the log before the merge
    /// that the flush ahead of it owes begins.
    Joins,
}

/// How the caller sends the drop.
#[derive(Clone, Copy, Debug)]
struct Shape {
    name: &'static str,
    /// The rows of a commit, and which commits are strict: every `strict`th.
    batch: u64,
    strict: u64,
    /// Posted all at once, with no wait for a reply.
    ahead: bool,
    /// The clock a person posts on beside the drop, or none.
    person: Option<usize>,
    /// The worker's own calls between a reply and the next commit, where work is in flight.
    lag: u64,
    pace: Pace,
    /// The rows of a batch of the fill that left the store: relaxed, at the batch limit
    /// with one strict commit behind the last, or smaller with each tenth strict.
    fill: u64,
}

const fn shape(name: &'static str, batch: u64, strict: u64) -> Shape {
    Shape {
        name,
        batch,
        strict,
        ahead: false,
        person: None,
        lag: 1,
        pace: Pace::Worker,
        fill: FILLS,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Ask {
    /// A commit of the drop, of this many rows.
    Drop(u64),
    Edit,
    /// The 50 rows from this one.
    Window(u64),
}

struct Posted {
    ask: Ask,
    batch: Option<(Batch, Durability)>,
    /// The request's bytes (`INTERFACE.md`), none for a read.
    bytes: usize,
    /// The worker's calls, the drop's commits it had served, a refused one counted, and
    /// each clock when it was first posted.
    calls: u64,
    served: u64,
    due: [u64; 3],
    /// A commit refused as busy that waits at the head to be served once more.
    tried: bool,
    /// What maintenance had written and the drop's commits had been charged when it
    /// was posted, and what its reply may wait for (`Allowed::wait`), set as it is
    /// accepted: a refused commit's flush is in it where it was served once more.
    wrote: u64,
    before: u64,
    owes: u64,
}

/// A person's request: the calls and the µs it waited, and the drop's commits served.
type Wait = (u64, u64, u64);

enum Turn {
    Call,
    Served,
    Reply(Posted, bool),
    Idle,
}

/// What one drop counted.
#[derive(Clone, Debug, Default)]
struct Count {
    commits: u64,
    /// The bytes of the keys the drop's accepted commits deleted, and their entries.
    committed: u64,
    entries: u64,
    /// `Busy` replies, commits served once more, and replies held.
    busy: u64,
    tried: u64,
    held: u64,
    /// The worker's calls that flushed nothing and that flushed, to the last reply and
    /// through the rest.
    replied_calls: u64,
    calls: [u64; 2],
    /// Freezes, flushes published, joins of the newest level and merges between levels.
    kinds: [u64; 4],
    /// The publications that left the oldest run another length, and their bytes.
    oldest: (u64, u64),
    /// Each clock at the last reply of the drop's commits, and at rest.
    replied: [u64; 3],
    rested: [u64; 3],
    /// What maintenance wrote, to the last reply and through the rest.
    behind: u64,
    written: u64,
    /// Each of the drop's commits: the calls and each clock between its post and its reply.
    waits: Vec<(u64, [u64; 3])>,
    /// The most bytes in files over live bytes, in thousandths, and at rest.
    ratio: u64,
    rest: u64,
    /// The person's windows and edits: the calls ahead of each, its wait in µs and the
    /// drop's commits served ahead of it; and the windows that did not return their 50
    /// rows.
    windows: Vec<Wait>,
    edits: Vec<Wait>,
    /// The windows at the first deleted key, and the file calls each made.
    inside: Vec<Wait>,
    reads: Vec<u64>,
    short: u64,
    /// The charge for a byte when the drop began, and the oldest run's length then,
    /// with the lengths of the runs above it.
    rate: u64,
    run: u64,
    above: Vec<u64>,
    /// The drop's commits that were not light: of more than 4,096 request bytes.
    heavy: u64,
    /// The charge of the drop's commits by their entries, each at the charge for a
    /// byte it was accepted at; and the shortest the oldest run was, the rest before
    /// the drop and each rewrite counted.
    charged: u64,
    least: u64,
    /// The commits whose reply came after maintenance had written more than they may
    /// wait for; and of those, or of all where there is none, the one it wrote most
    /// behind: the bytes, and what it might wait for.
    over: u64,
    late: (u64, u64),
}

struct Sim {
    store: Session,
    rows: u64,
    shape: Shape,
    now: [u64; 3],
    calls: u64,
    served: u64,
    waiting: VecDeque<Posted>,
    held: Option<(Posted, bool)>,
    /// The length of the oldest run listed, and the rows of the drop accepted.
    oldest: Option<u64>,
    dropped: u64,
    /// The edits made, and each row's version.
    edits: u64,
    versions: Vec<u32>,
    /// The charge for a byte as the debt holds it: read at the first commit and at
    /// each one that finds the store at rest, from the bytes its files then hold.
    rate: u64,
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

/// A commit sent again behind one call wherever it is answered `Busy`, then the calls
/// the debt owes.
fn sent(store: &mut Session, batch: &Batch, durability: Durability) {
    let mut calls = 0;
    while let Err(refusal) = store.commit(batch, durability) {
        assert_eq!(refusal, Refusal::Busy);
        let _ = store.maintain();
        calls += 1;
        assert!(calls < 1 << 20, "a batch of the fill is refused for ever");
    }
    store.own();
}

/// The calls the worker makes between a reply and the next batch of a fill at its pace,
/// where work is in flight. With eight the fill of 512,000 rows in batches of 1,000
/// rests in the four runs the slower phone's fill left, the three above the oldest to
/// the byte; with one to four it rests in one run, and with sixteen in three.
const BETWEEN: u64 = 8;

/// A commit at the worker's pace with no request beside it: one the store refuses as
/// busy is served once more behind the calls it waits for, its reply is held while it
/// waits for a call, and `BETWEEN` calls follow the reply where work is in flight.
fn paced(store: &mut Session, batch: &Batch, durability: Durability) {
    let mut tried = 0;
    while let Err(refusal) = store.commit(batch, durability) {
        assert_eq!(refusal, Refusal::Busy);
        let _ = store.maintain();
        while store.debt.state(0) == 1 {
            let _ = store.maintain();
        }
        tried += 1;
        assert!(tried < 1 << 20, "a batch of the fill is refused for ever");
    }
    if store.debt.state(request(batch)) == 1 {
        while store.debt.state(0) == 1 {
            let _ = store.maintain();
        }
    }
    for _ in 0..BETWEEN {
        if store.debt.state(0) == 2 {
            let _ = store.maintain();
        }
    }
}

/// The files of a store of `rows` rows of the harness at rest, filled in relaxed
/// batches of `fill` rows with one strict commit behind the last: at the batch limit,
/// each sent behind the calls the debt owes; smaller, each tenth strict, at the
/// worker's pace.
fn filled_files(rows: u64, fill: u64) -> Vec<Vec<u8>> {
    let mut store = Session::open(crate::debt::Seed::Sound, Options::default());
    store.sizes = Some(request);
    let last = Batch::new(queued(rows - 1)).unwrap();
    if fill != FILLS {
        paced(&mut store, &last, Durability::Strict);
    }
    for (place, from) in (0..rows).step_by(fill as usize).enumerate() {
        let entries = (from..rows.min(from + fill)).flat_map(|at| harness(at, 0));
        let strict = usize::from(fill != FILLS && place % 10 == 9);
        let durability = [Durability::Relaxed, Durability::Strict][strict];
        let batch = Batch::new(entries).unwrap();
        match fill == FILLS {
            true => sent(&mut store, &batch, durability),
            false => paced(&mut store, &batch, durability),
        }
    }
    if fill == FILLS {
        sent(&mut store, &last, Durability::Strict);
    }
    rest(&mut store);
    store.left()
}

impl Sim {
    /// A worker over the files of a filled store, at rest.
    fn over(left: &[Vec<u8>], rows: u64, shape: Shape) -> Self {
        let mut store = Session::over_names(crate::debt::Seed::Sound, Options::default(), left);
        store.sizes = Some(request);
        rest(&mut store);
        assert!(store.debt.resting());
        store.trace = Some(Vec::new());
        let count = Count {
            rate: crate::debt::rate(store.pool.held()),
            run: store.listed().0.last().copied().unwrap(),
            above: store.listed().0.split_last().unwrap().1.to_vec(),
            least: store.listed().0.last().copied().unwrap(),
            ..Count::default()
        };
        Sim {
            oldest: Some(count.run),
            store,
            rows,
            shape,
            now: [0; 3],
            calls: 0,
            served: 0,
            waiting: VecDeque::new(),
            held: None,
            dropped: 0,
            edits: 0,
            versions: vec![0; rows as usize],
            rate: 0,
            count,
        }
    }

    fn post(
        &mut self,
        ask: Ask,
        batch: Option<(Batch, Durability)>,
        into: [u64; 2],
        due: [u64; 3],
    ) {
        self.waiting.push_back(Posted {
            ask,
            bytes: batch.as_ref().map_or(0, |batch| request(&batch.0)),
            batch,
            calls: self.calls - into[0],
            served: self.served - into[1],
            due,
            tried: false,
            wrote: self.store.store.written().maintained,
            before: self.count.charged,
            owes: 0,
        });
    }

    fn spend(&mut self, part: usize, times: u64) {
        for (now, clock) in self.now.iter_mut().zip(&CLOCKS) {
            *now += times * clock.1[part];
        }
    }

    /// Behind a call or a commit: a publication that left the oldest run another length
    /// wrote it whole; and the bytes in files over the live bytes.
    fn sample(&mut self) {
        let oldest = self.store.listed().0.last().copied();
        if oldest != self.oldest {
            self.count.oldest.0 += 1;
            self.count.oldest.1 += oldest.unwrap_or(0);
            self.oldest = oldest;
            self.count.least = self.count.least.min(oldest.unwrap_or(0));
        }
        let disk: u64 = self.store.names().iter().map(|name| name.0).sum();
        let live = 516 * (self.rows - self.dropped) + 70;
        self.count.ratio = self.count.ratio.max(disk * 1000 / live);
    }

    /// One call of the worker's own.
    fn call(&mut self) -> Result<bool, Refusal> {
        let more = self.store.maintain();
        let call = self.store.trace.as_mut().unwrap().pop().unwrap();
        let flushed = usize::from(call.flushed() > 0);
        self.spend(flushed, 1);
        self.calls += 1;
        self.count.calls[flushed] += 1;
        if let Some(kind) = "FPJM".find(call.what) {
            self.count.kinds[kind] += 1;
        }
        self.sample();
        more
    }

    /// One turn of the worker's loop (`pump` and `own` in `session.mjs`).
    fn turn(&mut self) -> Turn {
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
        let (mut owed, none) = (self.store.debt.state(asked), head.is_none());
        let empty = self.store.store.written().held == 0;
        if self.shape.pace == Pace::Joins && asked != 0 && empty && owed == 1 {
            owed = 2;
        }
        let first = self.shape.pace == Pace::CallsFirst;
        if owed != 0 && (none || (owed == 1 && due.is_some()) || first) {
            let _ = self.call();
            return Turn::Call;
        }
        let Some(mut head) = self.waiting.pop_front() else {
            return Turn::Idle;
        };
        let Some((batch, durability)) = &head.batch else {
            let (seen, read) = self.window(head.ask);
            self.spend(3, 1);
            self.spend(6, read.unwrap_or(0));
            self.count.reads.extend(read);
            return Turn::Reply(head, seen);
        };
        let before = self.store.flushed();
        let rested = self.store.debt.resting() || self.rate == 0;
        let good = match self.store.commit(batch, *durability) {
            Ok(()) => true,
            Err(Refusal::Busy) => false,
            Err(refusal) => panic!("a commit was refused: {refusal}"),
        };
        let after = self.store.flushed();
        self.spend(2, after[0] + after[1] - before[0] - before[1]);
        let rows = match head.ask {
            Ask::Drop(rows) => rows,
            _ => 1,
        };
        self.spend([5, 4][usize::from(good)], rows);
        self.served += u64::from(matches!(head.ask, Ask::Drop(_)));
        if good && rested {
            self.rate = crate::debt::rate(self.store.pool.held());
        }
        if let (true, Ask::Drop(rows)) = (good, head.ask) {
            let light = head.bytes <= crate::debt::LIGHT;
            let charge = ENTRY * self.rate * batch.entries().count() as u64;
            self.count.charged += charge;
            // A commit that is not light waits for the charges accepted since it was
            // posted, its own among them; a light one with no call between for the
            // drop's to it, since no reply waited for the light commits before it.
            let slack = self.rate * FLOATED + Options::default().slice_bytes as u64;
            head.owes += self.count.charged - [head.before, 0][usize::from(light)] + slack;
            self.count.commits += 1;
            self.count.committed += batch.entries().map(|edit| edit.0.len()).sum::<usize>() as u64;
            self.count.entries += batch.entries().count() as u64;
            self.count.heavy += u64::from(!light);
            self.dropped += rows;
        }
        self.sample();
        // Its reply, an acceptance or a refusal, is held while the module says it waits;
        // a refusal is asked of as not light and is served once more behind the calls.
        let owed = self.store.debt.state([0, head.bytes][usize::from(good)]) == 1;
        if !good && owed && !head.tried {
            (head.tried, self.count.tried) = (true, self.count.tried + 1);
            head.owes += self.rate.max(self.count.rate) * crate::debt::THIRD;
            self.waiting.push_front(head);
            return Turn::Served;
        }
        head.tried = false;
        if owed && self.held.is_none() {
            (self.held, self.count.held) = (Some((head, good)), self.count.held + 1);
            return Turn::Served;
        }
        Turn::Reply(head, good)
    }

    /// A window of 50 rows, and whether it returned them. One at the first deleted key
    /// returns the rows that follow the drop's accepted commits, is judged by their
    /// count, and is read with the file calls it made.
    fn window(&mut self, ask: Ask) -> (bool, Option<u64>) {
        let Ask::Window(from) = ask else {
            unreachable!()
        };
        let (low, high, mut next, mut seen) = (key(from), b"n".to_vec(), from, true);
        let range = Range {
            lo: Bound::Included(&low),
            hi: Bound::Excluded(&high),
            limit: 50,
            reverse: false,
        };
        let kept = self.rows - self.rows / 10;
        if from == kept {
            let (answer, rows, calls) = self.store.ranged(range, true);
            let left = (self.rows - kept - self.dropped).min(50);
            return (answer == Ok(()) && rows == left, Some(calls));
        }
        let owed = self.store.store.written().owes;
        let ranged = self.store.store.range(range, &mut |found, _| {
            seen &= found == key(next);
            next += 1;
            true
        });
        self.store.debt.read(owed, self.store.store.written());
        (ranged == Ok(()) && seen && next == from + 50, None)
    }

    /// The person's arrivals that fell due in the turn that began at `began`: `turn`
    /// says that turn was a call of the worker's own, or served a commit of the drop,
    /// which is then counted ahead. An edit is the harness's of one of the rows kept. The
    /// window due with it is posted behind it and begins at the first deleted key; the
    /// window between two edits is of 50 of the rows kept.
    fn arrive(&mut self, clock: usize, began: u64, turn: [bool; 2], next: &mut [u64; 2]) {
        let kept = self.rows - self.rows / 10;
        loop {
            let which = usize::from(next[1] <= next[0]);
            let due = next[which];
            if due > self.now[clock] {
                return;
            }
            let into = turn.map(|turn| u64::from(turn && due > began));
            let scattered = |turn: u64| turn.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 32;
            if which == 0 {
                let from = match due % 500_000 {
                    0 => kept,
                    _ => (scattered(due / 250_000) * (kept - 50)) >> 32,
                };
                self.post(Ask::Window(from), None, into, [due; 3]);
            } else {
                let at = (scattered(self.edits) * kept) >> 32;
                let version = &mut self.versions[at as usize];
                let batch = edited(at, *version, self.edits, Edit::Harness, self.rows);
                *version += 1;
                self.edits += 1;
                self.post(Ask::Edit, Some((batch, Durability::Strict)), into, [due; 3]);
            }
            next[which] += [250_000, 500_000][which];
        }
    }

    /// The drop's next commit from the row `from`, and the row behind it.
    fn batch(&self, from: u64, posted: u64) -> (u64, Ask, (Batch, Durability)) {
        let to = self.rows.min(from + self.shape.batch);
        let deleted = |at: u64| {
            harness(at, 0).into_iter().map(|put| match put {
                Operation::Put(key, _) | Operation::Delete(key) => Operation::Delete(key),
            })
        };
        let batch = Batch::new((from..to).flat_map(deleted)).unwrap();
        let strict = (posted + 1).is_multiple_of(self.shape.strict);
        let durability = [Durability::Relaxed, Durability::Strict][usize::from(strict)];
        (to, Ask::Drop(to - from), (batch, durability))
    }

    /// The drop, then the rest of a store left alone. Returns what was counted; or how
    /// the store at rest is not the rows kept.
    fn run(mut self) -> Result<Count, String> {
        let shape = self.shape;
        let written = self.store.store.written().maintained;
        let (mut next, mut posted, mut replied) = (self.rows - self.rows / 10, 0u64, 0u64);
        let (mut posting, mut done, mut turns) = (Some(0), false, 0u64);
        let mut arrivals = [250_000, 500_000];
        loop {
            while next < self.rows && (shape.ahead || posting == Some(0)) {
                let (to, ask, batch) = self.batch(next, posted);
                self.post(ask, Some(batch), [0; 2], self.now);
                (next, posted, posting) = (to, posted + 1, None);
            }
            turns += 1;
            assert!(turns < 1 << 28, "the queue did not empty");
            let (began, served) = (self.now, self.served);
            let turn = self.turn();
            let call = [matches!(turn, Turn::Call), self.served > served];
            match turn {
                Turn::Call => posting = posting.map(|left: u64| left.saturating_sub(1)),
                Turn::Served => {}
                Turn::Reply(posted, good) => match posted.ask {
                    Ask::Window(_) | Ask::Edit if good || posted.ask != Ask::Edit => {
                        let clock = shape.person.unwrap();
                        let waited = (
                            self.calls - posted.calls,
                            self.now[clock] - posted.due[clock],
                            self.served - posted.served,
                        );
                        let inside = Ask::Window(self.rows - self.rows / 10);
                        match posted.ask {
                            Ask::Edit => self.count.edits.push(waited),
                            ask if ask == inside => self.count.inside.push(waited),
                            _ => self.count.windows.push(waited),
                        }
                        self.count.short += u64::from(!good);
                    }
                    _ if !good => {
                        self.count.busy += 1;
                        assert!(self.count.busy < 1 << 16, "a commit is refused for ever");
                        self.waiting.push_back(posted);
                    }
                    _ => {
                        let waited = [0, 1, 2].map(|clock| self.now[clock] - posted.due[clock]);
                        self.count.waits.push((self.calls - posted.calls, waited));
                        let wrote = self.store.store.written().maintained - posted.wrote;
                        let (was, over) = (self.count.over > 0, wrote > posted.owes);
                        self.count.over += u64::from(over);
                        if (over, wrote) >= (was, self.count.late.0) {
                            self.count.late = (wrote, posted.owes);
                        }
                        (replied, posting) = (replied + 1, Some(shape.lag));
                        done = next == self.rows && replied == posted_all(self.rows, shape);
                        self.count.replied = self.now;
                        self.count.replied_calls = self.calls;
                        self.count.behind = self.store.store.written().maintained - written;
                    }
                },
                Turn::Idle if done => break,
                Turn::Idle => posting = Some(0),
            }
            if let (Some(clock), false) = (shape.person, done) {
                self.arrive(clock, began[clock], call, &mut arrivals);
            }
        }
        // The rest of a store left alone: the calls the debt owes, then calls until one
        // owes nothing more.
        let mut alone = false;
        loop {
            alone |= !self.store.debt.owed();
            let more = self
                .call()
                .map_err(|refusal| format!("the rest was refused: {refusal}"))?;
            if alone && !more {
                break;
            }
            assert!(self.calls < 1 << 26, "the store does not rest");
        }
        assert_eq!(self.store.maintain(), Ok(false), "the rest left work owed");
        let mut count = self.count;
        count.rested = self.now;
        count.written = self.store.store.written().maintained - written;
        let held = read(&self.store);
        count.rest = held.ratio();
        let kept = self.rows - self.rows / 10;
        if (held.rows, held.live) != (5 * kept + 2, 516 * kept + 70) {
            return Err(format!(
                "the drop is not whole: the store at rest holds {} entries of {} B, and {kept} rows are {} of {} B",
                held.rows,
                held.live,
                5 * kept + 2,
                516 * kept + 70
            ));
        }
        Ok(count)
    }
}

/// The commits a drop of a tenth of `rows` rows is in `shape`.
fn posted_all(rows: u64, shape: Shape) -> u64 {
    (rows / 10).div_ceil(shape.batch)
}

fn seconds(us: u64) -> String {
    format!("{}.{:02}", us / 1_000_000, us % 1_000_000 / 10_000)
}

fn millionths(part: u64) -> String {
    format!("{}.{:02}", part / 1_000_000, part % 1_000_000 / 10_000)
}

fn thousandths(ratio: u64) -> String {
    format!("{}.{:03}", ratio / 1000, ratio % 1000)
}

/// The calls ahead of the request at `part` in 100, and its wait.
fn spread(waits: &[Wait], part: usize) -> String {
    let mut calls: Vec<u64> = waits.iter().map(|wait| wait.0).collect();
    calls.sort_unstable();
    let mut late: Vec<u64> = waits.iter().map(|wait| wait.1).collect();
    late.sort_unstable();
    let late = at(&late, part);
    format!(
        "{} calls and {}.{} ms",
        at(&calls, part),
        late / 1000,
        late % 1000 / 100
    )
}

/// What the law allows a drop (W10).
struct Allowed {
    /// The publications that leave the oldest run another length.
    rewrites: u64,
    /// The bytes maintenance wrote to the last reply.
    bytes: u64,
    /// Whether any commit may wait for a call.
    waits: bool,
}

/// The law of a drop that `count` counted in `shape` (W10).
///
/// Workload: a drop of E entries in C commits, e to a commit, over a store whose oldest
/// run is never shorter than B bytes from the rest before the drop to the rest behind
/// it, where the debt charges a commit r bytes of maintenance for a byte of the bounds,
/// an entry takes 128 of them, a call of the worker's own writes a slice of s bytes,
/// and the worker makes L such calls between a reply and the next commit where work is
/// in flight. r is read when a commit finds the store at rest, so it is taken commit
/// by commit; B is the run's shortest length and not its length at rest, since a
/// rewrite that drops rows leaves it shorter and one that takes in the levels above
/// leaves it longer. Counted: the publications that leave the oldest run another
/// length, each of which wrote it whole; the bytes maintenance wrote to the last reply;
/// and what it wrote between each commit's post and its reply. A run flushed from
/// deletes alone owes its merge into that run at once, and the merge is what the
/// worker's calls write when no flush is owed. Bound, at any size of the store:
///
/// - **by the charge**, where a reply is held: in commits that are not light, on replies
///   or all at once, and in light commits with no call between a reply and the next
///   (L = 0), which pass five sixths of a bound of the logs and wait there as the
///   others do. The bytes to the last reply are at most the sum of 128 · r · e and
///   C · L · s; and a commit's reply comes before maintenance has written the charges
///   accepted since it was posted, the float (r · 69,904) and a slice, with a flush's
///   charge (r · 1 MiB) where it was served once more. For a light commit those
///   charges are the drop's to that commit;
/// - **by the gaps**, in light commits each on the reply to the one before with L of 1
///   or more: no reply is held and no commit waits for a call, so the worker writes
///   only in the gaps. The bytes to the last reply are at most C · L · s;
/// - **the rewrites**, under either: those bytes over B, rounded up, which are the
///   rewrites begun by the last reply, and one more, which behind the last reply
///   takes what was flushed since the last began; and where a reply is held no more
///   than C, since a rewrite follows a freeze and a commit is at most one;
/// - of a drop that mixes light commits with commits that are not, nothing: a light
///   commit behind a held reply is neither paced by a gap nor waited for, and no case
///   here reads it. Such a count is refused by name.
///
/// At the batch limit the count is C whatever the worker: a commit is a freeze and a
/// freeze of deletes is a merge. What a worker can change there is what waits beside
/// the drop, which the person's clause holds.
fn allowed(count: &Count, shape: Shape) -> Result<Allowed, String> {
    if count.heavy != 0 && count.heavy != count.commits {
        return Err(format!(
            "the law says nothing of a drop that mixes {} light commits with {} that are not",
            count.commits - count.heavy,
            count.heavy
        ));
    }
    let lag = [shape.lag, 0][usize::from(shape.ahead)];
    let gaps = count.commits * lag * Options::default().slice_bytes as u64;
    let waits = count.heavy != 0 || lag == 0;
    let bytes = [gaps, count.charged + gaps][usize::from(waits)];
    let rewrites = bytes.div_ceil(count.least) + 1;
    Ok(Allowed {
        rewrites: [rewrites, rewrites.min(count.commits)][usize::from(waits)],
        bytes,
        waits,
    })
}

/// What the law allows a person's request beside a drop, between its post and its
/// reply: calls of the worker's own, and commits of the drop served, a refused one
/// counted. The worker takes no request while it serves a commit, which is one call
/// into the module for all its entries.
#[derive(Clone, Copy)]
struct Beside {
    calls: u64,
    served: u64,
}

/// Beside commits that are served at once and flushed before they stand alone past five
/// sixths of a bound: the call under way and the commit under way.
const ONE: Beside = Beside {
    calls: 1,
    served: 1,
};

/// Beside commits at the batch limit: the commit under way, served once more where the
/// store refused it first, and the calls that flush it, since an edit is light and
/// waits while the batch stands alone in the logs past five sixths of a bound. The
/// batch's 4 MiB are 128 slices; the run's own blocks, its publication and the flush a
/// refused commit waits for are fewer than as many again.
const LIMITS: Beside = Beside {
    calls: 2 * FLUSH,
    served: 2,
};

/// The slower phone beside three strict commits of 19,418, 19,418 and 12,364 rows over a
/// store filled in relaxed batches of 1,000 rows with each tenth strict: the most an
/// edit and a window at the first deleted key, posted together, waited from post to
/// reply, in µs, in its two runs. The model reads each within a fifth of them on that
/// phone's clock: its commit of one size took 448 to 524 ms on the phone, and its
/// seconds are a clock's. The phone's window of the rows kept waited as long, since its
/// page posted all three together behind the packet it was building; the model's is
/// posted 250 ms behind the edit and is not held to the phone's.
const PHONE: [[u64; 2]; 2] = [[995_950, 1_062_760], [1_102_420, 1_182_060]];

/// The person's requests of `waits` that waited for a commit of the drop or for more
/// than one call.
fn held_up(waits: &[Wait]) -> u64 {
    waits.iter().filter(|wait| wait.0 > 1 || wait.2 > 0).count() as u64
}

/// The law. Beside a person each request waits for at most `beside`'s calls and commits.
/// Where that is one call it holds at the 95th percentile as at the most. Beside
/// commits at the limit the 95th percentile is not judged: the requests that wait are
/// those posted while one commit is served and flushed, a twentieth of all or so, and
/// the 95th is one of them or not by a single request. They are counted in its place:
/// for each commit, no more than the person posts in the longest wait, and one. On the
/// slower phone's clock, over the phone's store and commits, the longest waits of an
/// edit and of a window at the first deleted key are the phone's within a fifth. Every
/// failure is stated.
fn law(count: &Count, shape: Shape, beside: Option<Beside>) -> Result<(), String> {
    let (allowed, mut failed) = (allowed(count, shape)?, Vec::new());
    if count.oldest.0 > allowed.rewrites || count.oldest.0 == 0 {
        failed.push(format!(
            "the oldest run was written {} times behind {} commits of {} entries, where the law allows {}",
            count.oldest.0, count.commits, count.entries, allowed.rewrites
        ));
    }
    if count.behind > allowed.bytes {
        failed.push(format!(
            "maintenance wrote {} B to the last reply, where the law allows {}",
            count.behind, allowed.bytes
        ));
    }
    let longest = count.waits.iter().map(|wait| wait.0).max().unwrap_or(0);
    if !allowed.waits && longest > 0 {
        failed.push(format!(
            "a commit waited {longest} calls for its reply, where none waits"
        ));
    }
    if allowed.waits && count.over > 0 {
        failed.push(format!(
            "{} commits were answered after maintenance wrote more than they wait for, one after {} B where its charge is {}",
            count.over, count.late.0, count.late.1
        ));
    }
    if count.rest > 1500 {
        failed.push(format!(
            "at rest the files hold {} times the live bytes",
            thousandths(count.rest)
        ));
    }
    if let (Some(clock), Some(beside)) = (shape.person, beside) {
        let ahead = |waits: &[Wait], part: usize| {
            let mut calls: Vec<u64> = waits.iter().map(|wait| wait.0).collect();
            calls.sort_unstable();
            at(&calls, part)
        };
        let most = |waits: &[Wait], what: fn(&Wait) -> u64| waits.iter().map(what).max();
        let (edits, kept) = (&count.edits, &count.windows);
        let windows = &[&kept[..], &count.inside[..]].concat();
        if edits.len() < 8 || windows.len() < 16 {
            failed.push(format!(
                "the person posted {} edits and {} windows, where the check needs 8 and 16",
                edits.len(),
                windows.len()
            ));
        }
        let late = beside.calls == 1 && (ahead(edits, 95) > 1 || ahead(windows, 95) > 1);
        let over = ahead(edits, 100) > beside.calls || ahead(windows, 100) > beside.calls;
        if late || over || count.short > 0 {
            failed.push(format!(
                "an edit waited for {} calls at the 95th percentile and {} at the most, and a window for {} and {}, and {} windows did not return their rows",
                ahead(edits, 95),
                ahead(edits, 100),
                ahead(windows, 95),
                ahead(windows, 100),
                count.short
            ));
        }
        let served = most(edits, |wait| wait.2).max(most(windows, |wait| wait.2));
        if served > Some(beside.served) {
            failed.push(format!(
                "{} commits of the drop were served ahead of one request, where the law allows {}",
                served.unwrap_or(0),
                beside.served
            ));
        }
        let inside = &count.inside;
        let longest = [edits, inside].map(|waits| most(waits, |wait| wait.1).unwrap_or(0));
        if beside.calls > 1 {
            let held = [held_up(edits), held_up(windows)];
            let longest = longest[0].max(most(windows, |wait| wait.1).unwrap_or(0));
            let posts = [500_000, 250_000].map(|every| longest / every + 1);
            if held[0] > count.commits * posts[0] || held[1] > count.commits * posts[1] {
                failed.push(format!(
                    "{} edits and {} windows waited for a commit or for more than one call, where the law allows {} and {} behind each of {} commits",
                    held[0], held[1], posts[0], posts[1], count.commits
                ));
            }
        }
        let near = |kind: usize| {
            let [least, most] = PHONE[kind];
            (least * 4 / 5..=most * 6 / 5).contains(&longest[kind])
        };
        if clock > 0 && shape.fill == 1_000 && !(near(0) && near(1)) {
            failed.push(format!(
                "an edit waited {} µs at the most and a window at the first deleted key {}, where the slower phone read {:?} and the model is held to a fifth of them",
                longest[0], longest[1], PHONE
            ));
        }
    }
    match failed.is_empty() {
        true => Ok(()),
        false => Err(failed.join("; ")),
    }
}

fn line(rows: u64, shape: Shape, count: &Count) -> String {
    let mut waits = count.waits.clone();
    waits.sort_by_key(|wait| wait.1[1]);
    let (median, most) = (waits[waits.len() / 2], waits[waits.len() - 1]);
    let posting = match (shape.ahead, shape.lag) {
        (true, _) => "all at once".to_string(),
        (false, lag) => format!("each on the reply to the one before and {lag} calls behind it"),
    };
    let allowed = allowed(count, shape);
    let mut text = format!(
        "{rows} rows, {}, {:?} ({} rows a commit, every {} strict, {posting}): {} commits of {} entries and {} B of keys; \
         maintenance wrote {} B to the last reply and {} B to rest, {:.1} for a byte of delete; \
         the oldest run of {} B under {:?} written {} times, {} B, where the law allows {}: the commits' charge is {} B, \
         {} of that run at its shortest, {} B, and {} of it at rest at the {} for a byte read there; \
         the bytes to the last reply are allowed {}; the most written behind a commit that waited {} B, where it waits for {}; \
         {} freezes, {} flushes published, {} joins, {} merges between levels; \
         calls {} to the last reply, and {} plain and {} flushing to rest; \
         to the last reply {} and {} s, to rest {} and {} s; \
         a commit waits for its reply {} calls and {} and {} s at the median, {} calls and {} and {} s at the most; \
         {} replies held, {} commits served once more, {} `Busy` replies; in files over live bytes {} at the most and {} at rest",
        shape.name,
        shape.pace,
        shape.batch,
        shape.strict,
        count.commits,
        count.entries,
        count.committed,
        count.behind,
        count.written,
        count.written as f64 / count.committed as f64,
        count.run,
        count.above,
        count.oldest.0,
        count.oldest.1,
        allowed.as_ref().map_or(0, |allowed| allowed.rewrites),
        count.charged,
        millionths(count.charged * 1_000_000 / count.least),
        count.least,
        millionths(ENTRY * count.rate * count.entries * 1_000_000 / count.run),
        count.rate,
        allowed.as_ref().map_or(0, |allowed| allowed.bytes),
        count.late.0,
        [0, count.late.1][usize::from(allowed.as_ref().is_ok_and(|allowed| allowed.waits))],
        count.kinds[0],
        count.kinds[1],
        count.kinds[2],
        count.kinds[3],
        count.replied_calls,
        count.calls[0],
        count.calls[1],
        seconds(count.replied[0]),
        seconds(count.replied[1]),
        seconds(count.rested[0]),
        seconds(count.rested[1]),
        median.0,
        seconds(median.1[0]),
        seconds(median.1[1]),
        most.0,
        seconds(most.1[0]),
        seconds(most.1[1]),
        count.held,
        count.tried,
        count.busy,
        thousandths(count.ratio),
        thousandths(count.rest),
    );
    if let Some(clock) = shape.person {
        let mut reads = count.reads.clone();
        reads.sort_unstable();
        let all = count
            .edits
            .iter()
            .chain(&count.windows)
            .chain(&count.inside);
        text = format!(
            "{text}\n    a person on {}: {} edits, ahead of one at the 95th percentile {}, at the most {}; \
             {} windows of the rows kept, at the 95th {}, at the most {}; \
             {} windows at the first deleted key, at the 95th {}, at the most {}, of {} file calls at the median and {} at the most; {} windows short; \
             {} edits and {} windows waited for a commit of the drop or for more than one call, \
             and at the most {} commits were served ahead of one request{}",
            CLOCKS[clock].0,
            count.edits.len(),
            spread(&count.edits, 95),
            spread(&count.edits, 100),
            count.windows.len(),
            spread(&count.windows, 95),
            spread(&count.windows, 100),
            count.inside.len(),
            spread(&count.inside, 95),
            spread(&count.inside, 100),
            at(&reads, 50),
            at(&reads, 100),
            count.short,
            held_up(&count.edits),
            held_up(&count.windows) + held_up(&count.inside),
            all.map(|wait| wait.2).max().unwrap_or(0),
            ["", "; the 95th percentile is not judged beside commits a batch at the limit or near it, where the requests that wait are counted"]
                [usize::from(shape.batch >= 19_418)],
        );
    }
    text
}

/// Each of `cases`, a size and a shape, over the files of its store's size, six at a
/// time, in order; the seeds are begun first, since they write most.
fn table(cases: &[(u64, Shape)]) -> Vec<Result<Count, String>> {
    let mut sizes: Vec<(u64, u64)> = cases.iter().map(|case| (case.0, case.1.fill)).collect();
    sizes.sort_unstable();
    sizes.dedup();
    type FilledStore = ((u64, u64), Vec<Vec<u8>>);
    let stores: Vec<FilledStore> = std::thread::scope(|scope| {
        let fills: Vec<_> = sizes
            .iter()
            .map(|&(rows, fill)| scope.spawn(move || ((rows, fill), filled_files(rows, fill))))
            .collect();
        fills.into_iter().map(|fill| fill.join().unwrap()).collect()
    });
    let mut order: Vec<usize> = (0..cases.len()).collect();
    order.sort_by_key(|&place| cases[place].1.pace != Pace::CallsFirst);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let counted = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..6 {
            scope.spawn(|| loop {
                let place = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(&place) = order.get(place) else {
                    break;
                };
                let (rows, shape) = cases[place];
                let left = &stores.iter().find(|store| store.0 == (rows, shape.fill));
                let left = &left.unwrap().1;
                let result = Sim::over(left, rows, shape).run();
                counted.lock().unwrap().push((place, result));
            });
        }
    });
    let mut counted = counted.into_inner().unwrap();
    counted.sort_by_key(|result| result.0);
    counted.into_iter().map(|result| result.1).collect()
}

/// What a case is read for: the law, with the most calls a person's request may wait
/// for where the shape states them; the design's reading, which is one rewrite; a
/// reading with no bound; a seed's refusal, which is these words whole; a seed that
/// keeps the law because it reads what the case at this place reads, count for count;
/// or the law with every rewrite it allows written, so that a bound of one less, the
/// charge's rewrites without the one behind the last reply, is refused here.
#[derive(Clone, Copy)]
enum Wants {
    Law(Option<Beside>),
    Whole,
    Once,
    Reading,
    Refused(&'static str),
    Same(usize),
}

/// The calls that write a batch at the limit, 4 MiB in slices of 32 KiB.
const FLUSH: u64 = (4 << 20) / (32 << 10);

/// The cases, at 512,000 rows where no size is stated. Three strict commits at the
/// batch limit on replies and at once; strict commits of 100 rows; light commits of 18
/// rows and of one, relaxed with each tenth strict; and beside a person on each clock
/// relaxed batches of 1,000 and of 2,000 rows with each tenth strict, the three at the
/// limit, the slower phone's three, of 19,418 rows over a store filled in relaxed
/// batches of 1,000 rows, and the light commits. Those three alone; and beside a person
/// on the seed's clock, which charges a commit its flushes alone and is refused by the
/// phone's longest waits. At 64,000 rows the limit's one commit, commits of 100
/// rows and light ones. The light commits again with no call between a reply and the
/// next, at both sizes, and with eight. At 112,000 rows commits of 100 rows, which
/// write every rewrite the law allows. Three readings on the slower clock: the three
/// at once beside a person, where a read waits behind every commit but the last; and
/// the design, the three at once on a worker that writes a commit behind a held reply
/// once the logs hold nothing, alone, where it writes the oldest run once, and beside a
/// person. Last the seed, a worker that makes its calls before it serves a request and
/// so merges behind every freeze of deletes: under relaxed batches beside a person;
/// under light commits; at the limit alone, where it is the worker, and beside a
/// person; and in commits of 100 rows at both sizes.
fn cases() -> Vec<(u64, Shape, Wants)> {
    let limit = shape("at the batch limit", LIMIT, 1);
    let hundreds = shape("commits of 100 rows", 100, 1);
    let light = shape("light commits", 18, 10);
    let ahead = Shape {
        ahead: true,
        ..limit
    };
    let phone = Shape {
        fill: 1_000,
        ..shape("the slower phone's commits", 19_418, 1)
    };
    let mut cases = vec![
        (512_000, limit, Wants::Law(None)),
        (512_000, ahead, Wants::Law(None)),
        (512_000, hundreds, Wants::Law(None)),
        (512_000, light, Wants::Law(None)),
        (512_000, shape("a row a commit", 1, 10), Wants::Law(None)),
    ];
    for clock in [0, 1] {
        let person = Some(clock);
        for batch in [1_000, 2_000] {
            let relaxed = shape("relaxed batches", batch, 10);
            cases.push((512_000, Shape { person, ..relaxed }, Wants::Law(Some(ONE))));
        }
        cases.push((512_000, Shape { person, ..limit }, Wants::Law(Some(LIMITS))));
        cases.push((512_000, Shape { person, ..phone }, Wants::Law(Some(LIMITS))));
        cases.push((512_000, Shape { person, ..light }, Wants::Law(Some(ONE))));
    }
    cases.push((512_000, phone, Wants::Law(None)));
    let unpaid = "an edit waited 242710 µs at the most and a window at the first deleted key 344760, where the slower phone read [[995950, 1062760], [1102420, 1182060]] and the model is held to a fifth of them";
    let person = Some(2);
    cases.push((512_000, Shape { person, ..phone }, Wants::Refused(unpaid)));
    for shape in [limit, hundreds, light, Shape { lag: 0, ..light }] {
        cases.push((64_000, shape, Wants::Law(None)));
    }
    for lag in [0, 8] {
        cases.push((512_000, Shape { lag, ..light }, Wants::Law(None)));
    }
    cases.push((112_000, hundreds, Wants::Whole));
    let person = Some(1);
    let design = Shape {
        pace: Pace::Joins,
        ..ahead
    };
    cases.push((512_000, Shape { person, ..ahead }, Wants::Reading));
    cases.push((512_000, design, Wants::Once));
    cases.push((512_000, Shape { person, ..design }, Wants::Reading));
    let pace = Pace::CallsFirst;
    let relaxed = Shape {
        person,
        pace,
        ..shape("relaxed batches", 1_000, 10)
    };
    let late = "the oldest run was written 12 times behind 52 commits of 256000 entries, where the law allows 6; \
                maintenance wrote 3077941472 B to the last reply, where the law allows 1084839936; \
                12 commits were answered after maintenance wrote more than they wait for, one after 310027470 B where its charge is 24169504; \
                an edit waited for 8309 calls at the 95th percentile and 10256 at the most, and a window for 8351 and 10441, \
                and 0 windows did not return their rows";
    cases.push((512_000, relaxed, Wants::Refused(late)));
    let merges = "the oldest run was written 15 times behind 2845 commits of 256000 entries, where the law allows 2; \
                  maintenance wrote 3886371840 B to the last reply, where the law allows 93224960; \
                  a commit waited 10507 calls for its reply, where none waits";
    cases.push((512_000, Shape { pace, ..light }, Wants::Refused(merges)));
    // At the limit alone no request waits while a reply is held, so the seed is the
    // worker; beside a person it is refused by what waits beside the drop.
    cases.push((512_000, Shape { pace, ..limit }, Wants::Same(0)));
    let beside = "an edit waited for 9603 calls at the 95th percentile and 10725 at the most, and a window for 9769 and 10727, \
                  and 0 windows did not return their rows";
    let seeded = Shape {
        pace,
        person,
        ..limit
    };
    cases.push((512_000, seeded, Wants::Refused(beside)));
    let hundred = "the oldest run was written 15 times behind 512 commits of 256000 entries, where the law allows 6; \
                   maintenance wrote 3885987386 B to the last reply, where the law allows 1099465216; \
                   15 commits were answered after maintenance wrote more than they wait for, one after 333045726 B where its charge is 4585504";
    cases.push((512_000, Shape { pace, ..hundreds }, Wants::Refused(hundred)));
    // At 64,000 rows the seed writes the oldest run as often as the law allows and no
    // more bytes than the charge: only a commit's wait for its reply refuses it.
    let small = "1 commits were answered after maintenance wrote more than they wait for, one after 34450908 B where its charge is 1639616";
    cases.push((64_000, Shape { pace, ..hundreds }, Wants::Refused(small)));
    let gapless = "1 commits were answered after maintenance wrote more than they wait for, one after 34457228 B where its charge is 28415936";
    let seeded = Shape {
        pace,
        lag: 0,
        ..light
    };
    cases.push((64_000, seeded, Wants::Refused(gapless)));
    cases
}

/// A count that mixes light commits with commits that are not is refused by name, and
/// the same count with none light is judged by its counts.
#[test]
fn a_drop_that_mixes_light_commits_with_others_is_not_judged() {
    let mixed = Count {
        commits: 3,
        heavy: 2,
        least: 1,
        ..Count::default()
    };
    let shape = shape("commits of 100 rows", 100, 1);
    let words = "the law says nothing of a drop that mixes 1 light commits with 2 that are not";
    assert_eq!(law(&mixed, shape, None), Err(words.to_string()));
    let whole = Count { heavy: 3, ..mixed };
    let judged = law(&whole, shape, None).unwrap_err();
    assert!(
        judged.starts_with("the oldest run was written 0 times"),
        "{judged}"
    );
}

/// A drop of the last tenth of a store in each shape of `cases`: each leaves the rows
/// kept and no other entry, rests under the space mark, writes the oldest run no more
/// often and no more bytes to the last reply than the law allows, and answers each
/// commit before maintenance has written what it waits for; beside relaxed batches and
/// light commits a person's edit and window wait for at most one call and the commit
/// under way, and beside three at the limit for at most that commit served twice and
/// the calls that flush it, which on the slower phone's clock over that phone's store
/// and commits is the phone's longest wait within a fifth. The design's worker writes that run
/// once behind three commits at the limit. The seed is refused by its rewrites, its
/// bytes, a commit's wait and the person's wait, each where the shape lets it differ
/// from the worker, and reads the worker's counts at the limit alone; a clock that
/// charges a commit its flushes alone is refused by the phone's longest waits.
#[test]
#[ignore = "hourly: a drop at the worker's pace by its shape, at 64,000, 112,000 and 512,000 rows"]
fn hourly_a_drop_keeps_its_law_at_the_workers_pace() {
    let began = std::time::Instant::now();
    let cases = cases();
    let stated: Vec<(u64, Shape)> = cases.iter().map(|case| (case.0, case.1)).collect();
    let all = table(&stated);
    let mut failed = Vec::new();
    for (&(rows, shape, wants), counted) in cases.iter().zip(&all) {
        let text = match counted {
            Ok(counted) => line(rows, shape, counted),
            Err(refusal) => format!("{rows} rows, {}: {refusal}", shape.name),
        };
        println!("{text}");
        let counted = counted.as_ref().map_err(String::clone);
        let read = |count: &Count| {
            let waits = count.waits.clone();
            (
                count.oldest,
                count.behind,
                count.written,
                count.calls,
                waits,
            )
        };
        let judged = match wants {
            Wants::Law(calls) => counted.and_then(|counted| law(counted, shape, calls)),
            Wants::Whole => counted.and_then(|counted| {
                let allowed = allowed(counted, shape)?.rewrites;
                match counted.oldest.0 == allowed {
                    true => law(counted, shape, None),
                    false => Err(format!(
                        "the law allows {allowed} rewrites and not all were written"
                    )),
                }
            }),
            Wants::Same(place) => counted.and_then(|counted| match &all[place] {
                Ok(worker) if read(worker) == read(counted) => law(counted, shape, None),
                _ => Err("the seed does not read what the worker reads".to_string()),
            }),
            Wants::Once => counted.and_then(|counted| match counted.oldest.0 {
                1 => Ok(()),
                times => Err(format!("the design wrote the oldest run {times} times")),
            }),
            Wants::Reading => counted.map(|_| ()),
            Wants::Refused(words) => {
                let beside = [ONE, LIMITS][usize::from(shape.batch >= 19_418)];
                match counted.and_then(|counted| law(counted, shape, Some(beside))) {
                    Err(refusal) if refusal == words => Ok(()),
                    other => Err(format!("the seed was answered {other:?}")),
                }
            }
        };
        if let Err(refusal) = judged {
            failed.push(format!("{text}\n    {refusal}"));
        }
    }
    assert_eq!(failed, Vec::<String>::new());
    println!("the drop at the worker's pace: {:?}", began.elapsed());
}
