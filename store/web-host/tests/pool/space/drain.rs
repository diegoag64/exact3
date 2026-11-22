//! A drain at the worker's pace, beside a person (LLP 1172.026.004.001 §2, U3). A store
//! of the harness's rows behind the pool takes a spell of offline edits, each of which
//! puts an outbox entry and deletes none, and rests. The outbox's owner then drains it:
//! strict commits that delete its entries in key order, each posted on the reply to the
//! one before, a call of the worker's own behind that reply where work is in flight.
//!
//! The worker's queue is taken turn by turn as `session.mjs` serves it, over the real
//! store and the real debt: a held reply posted, one call of the worker's own, or the
//! request at the head served. A commit the store refuses as busy while the module says
//! a commit that is not light waits is served once more behind those calls.
//!
//! Beside the drain a person posts a window of 50 rows every 250 ms and a strict
//! one-row edit of the harness every 500 ms, which puts an outbox entry and deletes the
//! one before it. The clock is in µs: a call of the worker's own that flushes no file,
//! one that flushes any, a file flush inside a commit, and a window. Counted: the calls
//! between each of the person's requests and its reply, the one under way among them,
//! the replies that were `Busy`, and the merges between levels that maintenance
//! published, each of which wrote the whole of the run that held the queue's entries.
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
    window: u64,
}

const CLOCKS: [Clock; 2] = [
    Clock {
        name: "the faster phone",
        call: 470,
        flush: 13_000,
        strict: 1_000,
        window: 1_000,
    },
    Clock {
        name: "the slower phone",
        call: 830,
        flush: 20_000,
        strict: 5_000,
        window: 2_000,
    },
];

/// The entries a freeze is owed at: a flush of a drain in commits of 8 or more holds
/// this many deletes in one stretch, less the entries of the edits beside it.
const FREEZE: u64 = 8_192;

/// The seeds: an owner or a worker that is not the rule.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Seed {
    None,
    /// A worker that makes every call the module asks for before it serves a request.
    CallsFirst,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Ask {
    /// An offline edit of the spell.
    Spell,
    /// A drain commit of this many deletes.
    Drain(u64),
    Edit,
    /// The 50 rows from this one.
    Window(u64),
}

struct Posted {
    ask: Ask,
    batch: Option<Batch>,
    /// The request's bytes (`INTERFACE.md`), none for a read.
    bytes: usize,
    /// The worker's calls and the clock when it was posted.
    calls: u64,
    due: u64,
    /// A commit refused as busy that waits at the head to be served once more.
    tried: bool,
}

enum Turn {
    Call,
    Served,
    Reply(Posted, bool),
    Idle,
}

/// What one phase counted.
#[derive(Clone, Debug, Default)]
struct Count {
    commits: u64,
    /// The bytes of keys and values the accepted commits held.
    committed: u64,
    /// `Busy` replies, commits served once more, and replies held.
    busy: u64,
    tried: u64,
    held: u64,
    /// The worker's calls that flushed nothing and that flushed.
    calls: [u64; 2],
    /// Freezes, flushes published, joins of the newest level and merges between levels,
    /// and the merges that left the oldest run another length.
    kinds: [u64; 4],
    oldest: u64,
    /// The clock at the last reply of the phase's own commits, and at its rest.
    replied: u64,
    rested: u64,
    /// What maintenance wrote, through the rest.
    written: u64,
    /// The person's windows and edits: the calls ahead of each and its wait in µs, and
    /// the windows that did not return their 50 rows.
    windows: Vec<(u64, u64)>,
    edits: Vec<(u64, u64)>,
    short: u64,
}

struct Sim {
    store: Session,
    rows: u64,
    clock: Clock,
    seed: Seed,
    now: u64,
    calls: u64,
    waiting: VecDeque<Posted>,
    held: Option<(Posted, bool)>,
    /// The length of the oldest run listed.
    oldest: Option<u64>,
    /// The edits made, and each row's version.
    edits: u64,
    versions: Vec<u32>,
    count: Count,
}

fn key(at: u64) -> Vec<u8> {
    match harness(at, 0).swap_remove(0) {
        Operation::Put(key, _) => key,
        Operation::Delete(_) => unreachable!(),
    }
}

fn outbox(sequence: u64) -> Vec<u8> {
    format!("o{sequence:015}").into_bytes()
}

fn request(batch: &Batch) -> usize {
    let edit = |(key, value): (&[u8], Option<&[u8]>)| 8 + key.len() + value.map_or(0, <[u8]>::len);
    4 + batch.entries().map(edit).sum::<usize>()
}

/// The files of a store of `rows` rows of the harness at rest, with the outbox entry of
/// the last sequence before the edits.
fn filled_files(rows: u64) -> Vec<Vec<u8>> {
    let mut store = Session::open(crate::debt::Seed::Sound, Options::default());
    store.sizes = Some(request);
    for from in (0..rows).step_by(100) {
        let batch = filled(from, Edit::Harness);
        store.commit(&batch, Durability::Strict).unwrap();
        store.own();
    }
    let last = Batch::new(queued(rows - 1)).unwrap();
    store.commit(&last, Durability::Strict).unwrap();
    store.own();
    rest(&mut store);
    store.left()
}

impl Sim {
    /// A worker over the files of a filled store, at rest.
    fn over(left: &[Vec<u8>], rows: u64, clock: Clock, seed: Seed) -> Self {
        let mut store = Session::over_names(crate::debt::Seed::Sound, Options::default(), left);
        store.sizes = Some(request);
        rest(&mut store);
        assert!(store.debt.resting());
        store.trace = Some(Vec::new());
        Sim {
            oldest: store.listed().0.last().copied(),
            store,
            rows,
            clock,
            seed,
            now: 0,
            calls: 0,
            waiting: VecDeque::new(),
            held: None,
            edits: 0,
            versions: vec![0; rows as usize],
            count: Count::default(),
        }
    }

    fn post(&mut self, ask: Ask, batch: Option<Batch>, into: u64, due: u64) {
        self.waiting.push_back(Posted {
            ask,
            bytes: batch.as_ref().map_or(0, request),
            batch,
            calls: self.calls - into,
            due,
            tried: false,
        });
    }

    /// One call of the worker's own.
    fn call(&mut self) -> Result<bool, Refusal> {
        let more = self.store.maintain();
        let call = self.store.trace.as_mut().unwrap().pop().unwrap();
        let flushed = usize::from(call.flushed() > 0);
        self.now += [self.clock.call, self.clock.flush][flushed];
        self.calls += 1;
        self.count.calls[flushed] += 1;
        if let Some(kind) = "FPJM".find(call.what) {
            self.count.kinds[kind] += 1;
        }
        if call.what == 'M' {
            let oldest = self.store.listed().0.last().copied();
            self.count.oldest += u64::from(oldest != self.oldest);
            self.oldest = oldest;
        }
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
        let (owed, none) = (self.store.debt.state(asked), head.is_none());
        let first = self.seed == Seed::CallsFirst;
        if owed != 0 && (none || (owed == 1 && due.is_some()) || first) {
            let _ = self.call();
            return Turn::Call;
        }
        let Some(mut head) = self.waiting.pop_front() else {
            return Turn::Idle;
        };
        let Some(batch) = &head.batch else {
            let seen = self.window(head.ask);
            self.now += self.clock.window;
            return Turn::Reply(head, seen);
        };
        let before = self.store.flushed();
        let good = match self.store.commit(batch, Durability::Strict) {
            Ok(()) => true,
            Err(Refusal::Busy) => false,
            Err(refusal) => panic!("a commit was refused: {refusal}"),
        };
        let after = self.store.flushed();
        self.now += (after[0] + after[1] - before[0] - before[1]) * self.clock.strict;
        if good {
            let bytes =
                |(key, value): (&[u8], Option<&[u8]>)| key.len() + value.map_or(0, <[u8]>::len);
            self.count.commits += 1;
            self.count.committed += batch.entries().map(bytes).sum::<usize>() as u64;
        }
        // Its reply, an acceptance or a refusal, is held while the module says it waits;
        // a refusal is asked of as not light and is served once more behind the calls.
        let owed = self.store.debt.state([0, head.bytes][usize::from(good)]) == 1;
        if !good && owed && !head.tried {
            (head.tried, self.count.tried) = (true, self.count.tried + 1);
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

    /// A window of 50 rows, and whether it returned them.
    fn window(&mut self, ask: Ask) -> bool {
        let Ask::Window(from) = ask else {
            unreachable!()
        };
        let (low, mut next, mut seen) = (key(from), from, true);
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
        ranged == Ok(()) && seen && next == from + 50
    }

    /// The harness's edit of a scattered row: online it deletes the outbox entry before
    /// its own, and offline it does not.
    fn edit(&mut self, online: bool) -> Batch {
        let (rows, edit) = (self.rows, self.edits);
        let at = ((edit.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 32) * rows) >> 32;
        let version = &mut self.versions[at as usize];
        let batch = edited(at, *version, edit, Edit::Harness, rows);
        *version += 1;
        self.edits += 1;
        if online {
            return batch;
        }
        let kept = batch.entries().filter_map(|(key, value)| match value {
            Some(value) => Some(Operation::Put(key.to_vec(), value.to_vec())),
            None if key[0] == b'o' => None,
            None => Some(Operation::Delete(key.to_vec())),
        });
        Batch::new(kept).unwrap()
    }

    /// The person's arrivals that fell due in the turn that began at `began`: `call`
    /// says that turn was a call of the worker's own, which is then counted ahead.
    fn arrive(&mut self, began: u64, call: bool, next: &mut [u64; 2]) {
        loop {
            let which = usize::from(next[1] < next[0]);
            let due = next[which];
            if due > self.now {
                return;
            }
            let into = u64::from(call && due > began);
            if which == 0 {
                let place = (due / 250_000).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 32;
                let from = (place * (self.rows - 50)) >> 32;
                self.post(Ask::Window(from), None, into, due);
            } else {
                let batch = self.edit(true);
                self.post(Ask::Edit, Some(batch), into, due);
            }
            next[which] += [250_000, 500_000][which];
        }
    }

    /// The outbox's owner: `entries` commits of the spell, or the drain of the entries
    /// from `head` in commits of `size`, each posted on the reply to the one before and
    /// one call behind it where work is in flight; a commit answered `Busy` is sent
    /// again, eight times at the most. With `person` the person posts beside it, first
    /// that many µs behind its first commit for a window and twice that for an edit, until
    /// its last reply. Then the rest of a store left alone. Returns what was counted.
    fn run(&mut self, entries: u64, size: u64, person: Option<u64>) -> Result<Count, String> {
        let written = self.store.store.written().maintained;
        let (start, drains) = (self.now, size != 0);
        // The drain leaves the last entry, which the next online edit deletes.
        let (mut head, end) = (self.rows - 1, self.rows - 1 + entries);
        let (mut left, mut posting, mut done) = (entries, Some(0), false);
        let first = person.unwrap_or(0);
        let mut arrivals = [start + first, start + 2 * first];
        let mut turns = 0u64;
        loop {
            if posting == Some(0) && left > 0 {
                let (ask, batch) = if drains {
                    let to = end.min(head + size);
                    let deletes = (head..to).map(|at| Operation::Delete(outbox(at)));
                    let batch = Batch::new(deletes).unwrap();
                    (left, head) = (end - to, to);
                    (Ask::Drain(batch.entries().count() as u64), batch)
                } else {
                    left -= 1;
                    (Ask::Spell, self.edit(false))
                };
                self.post(ask, Some(batch), 0, self.now);
                posting = None;
            }
            turns += 1;
            assert!(turns < 1 << 28, "the queue did not empty");
            let began = self.now;
            let turn = self.turn();
            let call = matches!(turn, Turn::Call);
            match turn {
                Turn::Call => posting = posting.map(|left: u64| left.saturating_sub(1)),
                Turn::Served => {}
                Turn::Reply(posted, good) => match posted.ask {
                    Ask::Window(_) => {
                        let waited = (self.calls - posted.calls, self.now - posted.due);
                        self.count.windows.push(waited);
                        self.count.short += u64::from(!good);
                    }
                    _ if !good => {
                        self.count.busy += 1;
                        if self.count.busy > 8 {
                            return Err(format!(
                                "a commit of {} request bytes was answered `Busy` nine times",
                                posted.bytes
                            ));
                        }
                        self.waiting.push_back(posted);
                    }
                    Ask::Edit => {
                        let waited = (self.calls - posted.calls, self.now - posted.due);
                        self.count.edits.push(waited);
                    }
                    Ask::Spell | Ask::Drain(_) => {
                        posting = Some(1);
                        (done, self.count.replied) = (left == 0, self.now);
                    }
                },
                Turn::Idle if done => break,
                Turn::Idle => posting = Some(0),
            }
            if person.is_some() && !done {
                self.arrive(began, call, &mut arrivals);
            }
        }
        self.count.replied -= start;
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
        self.store.trace.as_mut().unwrap().clear();
        let mut count = std::mem::take(&mut self.count);
        count.rested = self.now - start - count.replied;
        count.written = self.store.store.written().maintained - written;
        Ok(count)
    }
}

/// One case: a spell of `spell` offline edits over a store of the files `left` and its
/// rest, then the drain in commits of `size` beside a person, and its rest. The person's
/// first window is 250 ms behind the drain's first commit and the first edit 500 ms;
/// where the drain is one commit, both are posted with it. Returns the spell and the
/// drain as counted; or how the drain was not finished, or how the store at rest is not
/// the store with its queue drained.
fn case(
    left: &[Vec<u8>],
    (rows, spell, size): (u64, u64, u64),
    clock: Clock,
    seed: Seed,
) -> Result<[Count; 2], String> {
    let mut sim = Sim::over(left, rows, clock, seed);
    let offline = sim.run(spell, 0, None)?;
    let held = read(&sim.store);
    let whole = (5 * rows + 2 + spell, 516 * rows + 70 + 56 * spell);
    assert_eq!((held.rows, held.live), whole, "the spell at rest");
    let drain = sim.run(spell, size, Some([250_000, 0][usize::from(size == spell)]))?;
    let held = read(&sim.store);
    if (held.rows, held.live) != (5 * rows + 2, 516 * rows + 70) {
        return Err(format!(
            "the queue is not drained: the store at rest holds {} entries of {} B",
            held.rows, held.live
        ));
    }
    Ok([offline, drain])
}

fn seconds(us: u64) -> String {
    format!("{}.{:02}", us / 1_000_000, us % 1_000_000 / 10_000)
}

/// The calls ahead of the request at `part` in 100, and its wait.
fn spread(waits: &[(u64, u64)], part: usize) -> String {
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

fn line(
    (rows, spell, size): (u64, u64, u64),
    clock: Clock,
    [offline, drain]: &[Count; 2],
) -> String {
    format!(
        "{rows} rows, {spell} edits offline, drained in commits of {size} on {}: the spell made {} merges between levels; \
         the drain {} commits of its own and the person's in {} s and its rest {} s; {} `Busy` replies, {} commits served once more, {} replies held; \
         maintenance wrote {} B, {:.1} for a byte committed; calls {} plain and {} flushing; {} freezes, {} flushes published, {} joins, \
         {} merges between levels where the law allows {}, the oldest run written {} times\n    \
         a person: {} edits, ahead of one at the 95th percentile {}, at the most {}; {} windows, at the 95th {}, at the most {}, {} short",
        clock.name,
        offline.kinds[3],
        drain.commits,
        seconds(drain.replied),
        seconds(drain.rested),
        drain.busy,
        drain.tried,
        drain.held,
        drain.written,
        drain.written as f64 / drain.committed.max(1) as f64,
        drain.calls[0],
        drain.calls[1],
        drain.kinds[0],
        drain.kinds[1],
        drain.kinds[2],
        drain.kinds[3],
        spell / FREEZE + 1,
        drain.oldest,
        drain.edits.len(),
        spread(&drain.edits, 95),
        spread(&drain.edits, 100),
        drain.windows.len(),
        spread(&drain.windows, 95),
        spread(&drain.windows, 100),
        drain.short,
    )
}

/// The law of a drain at the worker's pace (W10). Workload: the D entries a spell past
/// the line left, deleted in strict commits of 8 or more, each posted on the reply to
/// the one before, with a person's windows and edits beside it. Counted: the calls of
/// the worker's own between each of the person's requests and its reply, the `Busy`
/// replies, and the merges between levels published. Bound, at any size of the store:
/// one call for a window and for an edit; no `Busy` reply; and D / 8,192 merges and one
/// more. Every failure is stated.
fn law(spell: u64, [offline, drain]: &[Count; 2], floor: usize) -> Result<(), String> {
    let most = |waits: &[(u64, u64)]| waits.iter().map(|wait| wait.0).max().unwrap_or(0);
    let (edit, window, mut failed) = (most(&drain.edits), most(&drain.windows), Vec::new());
    if drain.edits.len() < floor || drain.windows.len() < 2 * floor {
        failed.push(format!(
            "the person posted {} edits and {} windows, where the check needs {floor} and {}",
            drain.edits.len(),
            drain.windows.len(),
            2 * floor
        ));
    }
    if window > 1 || drain.short > 0 {
        failed.push(format!(
            "a window waited for {window} calls, and {} did not return their rows",
            drain.short
        ));
    }
    if edit > 1 {
        failed.push(format!("an edit waited for {edit} calls"));
    }
    if drain.busy + offline.busy > 0 {
        failed.push(format!("{} commits were answered `Busy`", drain.busy));
    }
    let allowed = spell / FREEZE + 1;
    if offline.kinds[3] == 0 || drain.kinds[3] > allowed {
        failed.push(format!(
            "the drain published {} merges between levels behind the spell's {}, where its law allows {allowed}",
            drain.kinds[3], offline.kinds[3]
        ));
    }
    match failed.is_empty() {
        true => Ok(()),
        false => Err(failed.join("; ")),
    }
}

/// What a case is read for: the law with a floor of the person's edits, the reading of
/// the whole spell in one commit, or a seed's refusal, which is these words, counts and all.
#[derive(Clone, Copy)]
enum Wants {
    Law(usize),
    Whole,
    Refused(&'static str),
}

type Stated = ((u64, u64, u64), usize, Seed, Wants);

/// Each of `cases` over the files of its store's size, six at a time, in order.
fn table(cases: &[Stated]) -> Vec<Result<[Count; 2], String>> {
    let mut sizes: Vec<u64> = cases.iter().map(|case| case.0 .0).collect();
    sizes.sort_unstable();
    sizes.dedup();
    let stores: Vec<(u64, Vec<Vec<u8>>)> = std::thread::scope(|scope| {
        let fills: Vec<_> = sizes
            .iter()
            .map(|&rows| scope.spawn(move || (rows, filled_files(rows))))
            .collect();
        fills.into_iter().map(|fill| fill.join().unwrap()).collect()
    });
    let next = std::sync::atomic::AtomicUsize::new(0);
    let counted = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..6 {
            scope.spawn(|| loop {
                let place = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(&(shape, clock, seed, _)) = cases.get(place) else {
                    break;
                };
                let left = &stores.iter().find(|store| store.0 == shape.0).unwrap().1;
                let result = case(left, shape, CLOCKS[clock], seed);
                counted.lock().unwrap().push((place, result));
            });
        }
    });
    let mut counted = counted.into_inner().unwrap();
    counted.sort_by_key(|result| result.0);
    counted.into_iter().map(|result| result.1).collect()
}

/// The whole spell in one commit over a rested store, with a window and an edit posted
/// behind it: it is admitted and answered `Busy` not once, its reply is held, and it
/// writes the run that holds the entries once. The edit posted with it is not light
/// while the logs hold the spell's deletes, and waits for more than a call; and where
/// the logs held records the commit is served once more, and the window waits with it.
fn whole([_, drain]: &[Count; 2]) -> Result<(), String> {
    let most = |waits: &[(u64, u64)]| waits.iter().map(|wait| wait.0).max().unwrap_or(0);
    let read = (drain.busy, drain.held, drain.kinds[3]);
    match (read, most(&drain.edits)) {
        ((0, 1, 1), 2..) => Ok(()),
        (read, edit) => Err(format!(
            "one commit of the whole spell read {read:?}, and an edit waited for {edit} calls"
        )),
    }
}

/// A spell of 30,000 offline edits over 64,000 rows and over 512,000, drained in
/// commits of 10 on each clock and of 100 on the slower: each keeps the law. Then the
/// whole spell in one commit. Two seeds at 64,000 rows: the owner that deletes an
/// entry a commit, refused by its merges, and the worker that makes its calls before
/// it serves a request, refused by a window's wait.
#[test]
#[ignore = "hourly: a drain at the worker's pace beside a person, at 64,000 and 512,000 rows"]
fn hourly_a_drain_beside_a_person_keeps_its_law_at_the_workers_pace() {
    let began = std::time::Instant::now();
    const SPELL: u64 = 30_000;
    let mut cases: Vec<Stated> = Vec::new();
    for rows in [64_000, 512_000] {
        cases.push(((rows, SPELL, 10), 0, Seed::None, Wants::Law(6)));
        cases.push(((rows, SPELL, 10), 1, Seed::None, Wants::Law(6)));
        cases.push(((rows, SPELL, 100), 1, Seed::None, Wants::Law(2)));
        cases.push(((rows, SPELL, SPELL), 1, Seed::None, Wants::Whole));
    }
    let merges = Wants::Refused(
        "the drain published 8 merges between levels behind the spell's 2, where its law allows 4",
    );
    cases.push(((64_000, SPELL, 1), 1, Seed::None, merges));
    let waits = Wants::Refused(
        "a window waited for 1480 calls, and 0 did not return their rows; an edit waited for 1480 calls",
    );
    cases.push(((64_000, SPELL, 10), 1, Seed::CallsFirst, waits));
    let counted = table(&cases);
    let mut failed = Vec::new();
    for (&(shape, clock, _, wants), counted) in cases.iter().zip(&counted) {
        let text = match counted {
            Ok(counted) => line(shape, CLOCKS[clock], counted),
            Err(refusal) => format!("{shape:?} on {}: {refusal}", CLOCKS[clock].name),
        };
        println!("{text}");
        let counted = counted.as_ref().map_err(String::clone);
        let judged = match wants {
            Wants::Law(floor) => counted.and_then(|counted| law(SPELL, counted, floor)),
            Wants::Whole => counted.and_then(whole),
            Wants::Refused(words) => match counted.and_then(|counted| law(SPELL, counted, 6)) {
                Err(refusal) if refusal == words => Ok(()),
                other => Err(format!("the seed was answered {other:?}")),
            },
        };
        if let Err(refusal) = judged {
            failed.push(format!("{text}\n    {refusal}"));
        }
    }
    assert_eq!(failed, Vec::<String>::new());
    println!("the drain at the worker's pace: {:?}", began.elapsed());
}
