//! The pace of maintenance (LLP 1172.026.004 §5): writes sent back to back, with no
//! maintenance request from the caller, are slowed by the debt and not refused, and none
//! waits for more calls than its charge at the store's size. The worker's loop is
//! modelled here as it is written in `session.mjs`: after a commit's reply, maintenance
//! calls while the session's debt is owed, then the next write.
use crate::debt::{rate, share, Debt, Seed, FLAT, FLOAT, THIRD};
use crate::pool::{Pool, FILES, PIECE, UNIT};
use exact_store_api::{Batch, Durability, Epoch, Operation, Range, Refusal, Store, StoreDirectory};
use exact_store_files::{FileLayer, FileNumber, Refusal as FileRefusal};
use exact_store_web::{Host, Options, Pace, WebDirectory, WebStore};
use std::{cell::Cell, cell::RefCell, path::Path, rc::Rc};

/// The worker's fixed names as files in memory. The crash model's disk holds 16 MiB a
/// file, which a store of 64,000 rows passes.
#[derive(Clone, Default)]
pub(super) struct Names(
    Rc<RefCell<[Vec<u8>; FILES + 2]>>,
    Rc<Cell<(bool, u64)>>,
    /// The count of file calls past which a read is refused, where it is not zero.
    Rc<Cell<u64>>,
    /// The flushes so far: of the manifest's slots, and of the pool's files.
    Rc<Cell<[u64; 2]>>,
);

impl Names {
    /// Counts a file call, and says whether the origin has no room for a pool file's unit.
    fn call(&self) -> bool {
        let (full, calls) = self.1.get();
        self.1.set((full, calls + 1));
        full
    }
}

impl FileLayer for Names {
    fn len(&mut self, file: FileNumber) -> Result<u64, FileRefusal> {
        self.call();
        Ok(self.0.borrow()[file as usize].len() as u64)
    }

    fn read(&mut self, file: FileNumber, at: u64, out: &mut [u8]) -> Result<(), FileRefusal> {
        self.call();
        if self.2.get() != 0 && self.1.get().1 > self.2.get() {
            return Err(FileRefusal::Host("the origin refused a read".into()));
        }
        let files = self.0.borrow();
        let bytes = files[file as usize].get(at as usize..at as usize + out.len());
        out.copy_from_slice(bytes.ok_or(FileRefusal::ShortRead)?);
        Ok(())
    }

    fn write(&mut self, file: FileNumber, at: u64, bytes: &[u8]) -> Result<(), FileRefusal> {
        // A hand-out writes a pool file's unit at its start.
        if self.call() && file > 1 && at == 0 && bytes.len() == UNIT {
            return Err(FileRefusal::NoSpace);
        }
        let (file, at) = (&mut self.0.borrow_mut()[file as usize], at as usize);
        file.resize(file.len().max(at + bytes.len()), 0);
        file[at..at + bytes.len()].copy_from_slice(bytes);
        Ok(())
    }

    fn truncate(&mut self, file: FileNumber, length: u64) -> Result<(), FileRefusal> {
        self.call();
        self.0.borrow_mut()[file as usize].resize(length as usize, 0);
        Ok(())
    }

    fn flush(&mut self, file: FileNumber) -> Result<(), FileRefusal> {
        self.call();
        let mut flushed = self.3.get();
        flushed[usize::from(file > 1)] += 1;
        self.3.set(flushed);
        Ok(())
    }
}

/// An origin whose allowance a test sets: none, as a browser that states no quota.
struct Origin(Pool<Names>, Rc<Cell<Option<u64>>>);

impl Host for Origin {
    type Files = Pool<Names>;

    fn files(&self, _: &Path) -> Result<Pool<Names>, Refusal> {
        Ok(self.0.clone())
    }

    fn claim_writer(&self, _: &mut Pool<Names>, _: Epoch) -> Result<(), Refusal> {
        Ok(())
    }

    fn busy(&self, _: &Path) -> bool {
        false
    }

    fn allowance(&self, _: &Pool<Names>) -> Option<u64> {
        self.1.get()
    }
}

/// The module's session: the store over the pool, one pool step after each accepted
/// call, and the debt.
pub(super) struct Session {
    pub(super) pool: Pool<Names>,
    names: Names,
    directory: WebDirectory<Origin>,
    options: Options,
    allowance: Rc<Cell<Option<u64>>>,
    pub(super) store: WebStore<Pool<Names>>,
    pub(super) debt: Debt,
    /// How the pool step of the last accepted call went, as the module's `served`.
    pub(super) served: Result<bool, Refusal>,
    /// What the maintenance calls have paid: what each wrote, and a unit where less.
    pub(super) paid: u64,
    /// The bytes the files held when the last commit was charged.
    sized: u64,
    /// The request bytes of a batch, where the debt is told them as the module tells it;
    /// with none every commit is charged as one that is not light.
    pub(super) sizes: Option<fn(&Batch) -> usize>,
    /// The flushes published, one for each freeze: the calls that left the logs holding
    /// less.
    pub(super) flushes: u64,
    /// Each call of the worker's own since the trace was last taken, where one is kept.
    pub(super) trace: Option<Vec<Call>>,
}

/// One maintenance call, for the trace of a wait: what its manifest write published (a
/// freeze `F`, a flush's run `P`, a join of the newest level `J`, a merge between levels
/// `M`, or nothing `-`), and the file flushes it made: the store's of a manifest slot,
/// the store's of a log or a run, and its pool step's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Call {
    pub(super) what: char,
    pub(super) flushes: [u64; 3],
}

impl Call {
    pub(super) fn flushed(&self) -> u64 {
        self.flushes.iter().sum()
    }
}

impl Session {
    pub(super) fn open(seed: Seed, options: Options) -> Self {
        Self::over(seed, options, None, FILES)
    }

    /// A store over a pool of `files` files, on an origin that states `allowance`.
    fn over(seed: Seed, options: Options, allowance: Option<u64>, files: usize) -> Self {
        Self::opened(seed, options, allowance, files, Names::default())
    }

    /// A new worker over the bytes an earlier one left under the fixed names.
    pub(super) fn over_names(seed: Seed, options: Options, left: &[Vec<u8>]) -> Self {
        let names = Names::default();
        names.0.borrow_mut().clone_from_slice(left);
        Self::opened(seed, options, None, FILES, names)
    }

    fn opened(
        seed: Seed,
        options: Options,
        allowance: Option<u64>,
        files: usize,
        names: Names,
    ) -> Self {
        let pool = Pool::new(names.clone(), PIECE);
        let allowance = Rc::new(Cell::new(allowance));
        let origin = Origin(pool.clone(), allowance.clone());
        let directory = WebDirectory::with_options(origin, options).unwrap();
        let (store, served, _) = pool.open(&directory, files, 1, 0).unwrap();
        let mut debt = Debt::default();
        debt.seed = seed;
        debt.open(store.written(), pool.held());
        Self {
            pool,
            names,
            directory,
            options,
            allowance,
            store,
            debt,
            served,
            paid: 0,
            sized: 0,
            sizes: None,
            flushes: 0,
            trace: None,
        }
    }

    /// The file flushes so far: of the manifest's slots, and of the pool's files.
    pub(super) fn flushed(&self) -> [u64; 2] {
        self.names.3.get()
    }

    /// The list the newer slot states: each run's length, newest first, and its logs.
    pub(super) fn listed(&self) -> (Vec<u64>, u32) {
        let names = self.names.0.borrow();
        let word =
            |slot: &[u8], at: usize| u32::from_le_bytes(slot[at..at + 4].try_into().unwrap());
        let long =
            |slot: &[u8], at: usize| u64::from_le_bytes(slot[at..at + 8].try_into().unwrap());
        let slot = names[..2]
            .iter()
            .filter(|slot| slot.len() >= 44)
            .max_by_key(|slot| long(slot, 16));
        let Some(slot) = slot else {
            return (Vec::new(), 0);
        };
        let runs = word(slot, 36) as usize;
        let lengths = (0..runs).map(|run| long(slot, 44 + 16 * run)).collect();
        (lengths, word(slot, 40 + 16 * runs))
    }

    /// The origin has room for a pool file's unit, or none.
    pub(super) fn room(&self, room: bool) {
        self.names.1.set((!room, self.names.1.get().1));
    }

    fn file_calls(&self) -> u64 {
        self.names.1.get().1
    }

    /// Each fixed name as the origin holds it: its length and its first 184 bytes, which
    /// are a slot whole and the start of a pool file's unit.
    pub(super) fn names(&self) -> Vec<(u64, Vec<u8>)> {
        let head = |file: &Vec<u8>| (file.len() as u64, file[..file.len().min(184)].to_vec());
        self.names.0.borrow().iter().map(head).collect()
    }

    /// A close, and the bytes the worker leaves under its fixed names.
    pub(super) fn left(self) -> Vec<Vec<u8>> {
        self.directory.close(self.store).unwrap();
        self.names.0.take().to_vec()
    }

    /// Reads fail from the `after`th file call from now, or never again at zero.
    pub(super) fn fail_reads(&self, after: u64) {
        let at = [0, self.file_calls() + after][usize::from(after != 0)];
        self.names.2.set(at);
    }

    /// A close and an open of the same files, as a worker started again: a new debt.
    pub(super) fn reopen(self) -> Self {
        let seed = self.debt.seed;
        self.directory.close(self.store).unwrap();
        let (store, _, _) = self.pool.open(&self.directory, FILES, 1, 0).unwrap();
        let mut debt = Debt::default();
        debt.seed = seed;
        debt.open(store.written(), self.pool.held());
        Self {
            store,
            debt,
            ..self
        }
    }

    /// The module's `commit`: the call's answer stands, whatever its pool step met.
    pub(super) fn commit(&mut self, batch: &Batch, durability: Durability) -> Result<(), Refusal> {
        let result = self.store.commit(batch, durability);
        let (pace, size) = (self.store.written(), self.pool.held());
        self.sized = size;
        match result {
            Ok(()) => self.debt.charge(
                pace,
                size,
                self.sizes.map_or(usize::MAX, |sizes| sizes(batch)),
            ),
            Err(Refusal::Busy) => self.debt.refuse(pace, size, share(batch, &self.options)),
            Err(_) => {}
        }
        self.served = self
            .pool
            .serve(result.is_ok(), &mut self.store, 1, |_| Ok(()));
        result
    }

    /// The module's `range`: the rows it returns, and the file calls it made.
    pub(super) fn range(&mut self, range: Range) -> (u64, u64) {
        let (result, rows, calls) = self.ranged(range, true);
        assert_eq!(result, Ok(()));
        (rows, calls)
    }

    /// The module's `range` with its answer: the debt is told what the range left owed
    /// whether or not it was answered. `tells` is false for a module that tells the debt
    /// only of a range it answered.
    pub(super) fn ranged(&mut self, range: Range, tells: bool) -> (Result<(), Refusal>, u64, u64) {
        let (owed, before, mut rows) = (self.store.written().owes, self.file_calls(), 0);
        let result = self.store.range(range, &mut |_, _| (rows += 1, true).1);
        if tells || result.is_ok() {
            self.debt.read(owed, self.store.written());
        }
        (result, rows, self.file_calls() - before)
    }

    /// The module's `maintain`.
    pub(super) fn maintain(&mut self) -> Result<bool, Refusal> {
        let Pace {
            maintained: before,
            held,
            ..
        } = self.store.written();
        let traced = self.trace.as_ref().map(|_| (self.listed(), self.flushed()));
        let result = self.store.maintain();
        let stored = self.flushed();
        self.flushes += u64::from(self.store.written().held < held);
        self.served = self
            .pool
            .serve(result.is_ok(), &mut self.store, 1, WebStore::claim);
        if let Some(((runs, logs), before)) = traced {
            let (after, step) = (self.listed(), self.flushed());
            let level = self.options.level_bytes;
            let what = match (after.1.cmp(&logs), after.0.len() < runs.len()) {
                _ if stored[0] == before[0] => '-',
                (std::cmp::Ordering::Greater, _) => 'F',
                (std::cmp::Ordering::Less, _) => 'P',
                (_, true) => {
                    let taken = runs.len() - after.0.len() + 1;
                    let from = runs.iter().zip(&after.0).position(|(a, b)| a != b);
                    let inputs = &runs[from.unwrap_or(0)..][..taken];
                    [b'M', b'J'][usize::from(inputs.iter().all(|run| *run < level))] as char
                }
                _ => '?',
            };
            let flushes = [
                stored[0] - before[0],
                stored[1] - before[1],
                step[0] + step[1] - stored[0] - stored[1],
            ];
            self.trace.as_mut().unwrap().push(Call { what, flushes });
        }
        let more = result.map(|more| more || self.served == Ok(true));
        let pace = self.store.written();
        self.paid += (pace.maintained - before).max(UNIT as u64);
        let step = self.served.as_ref().err();
        self.debt.pay(pace, more.as_ref().ok().copied(), step);
        more
    }

    /// The worker's own calls after a reply: while the debt is owed. A refused one is
    /// its last until the next commit.
    pub(super) fn own(&mut self) -> u64 {
        let mut calls = 0;
        while self.debt.owed() {
            let _ = self.maintain();
            calls += 1;
            if calls == 1 << 20 {
                break;
            }
        }
        calls
    }

    /// The worker's loop once a reply is posted and no request arrives (`session.mjs`):
    /// the calls the debt owes, then, 250 ms later, those of a store left alone, until
    /// one owes nothing more. A call that is refused, or whose pool step is, is the last
    /// and arms no rest. `forgets` is a worker that drops a refused pool step.
    pub(super) fn left_alone(&mut self, forgets: bool) -> u64 {
        let (mut calls, mut alone) = (0, false);
        loop {
            alone |= !self.debt.owed();
            let more = self.maintain();
            calls += 1;
            let refused = more.is_err() || (self.served.is_err() && !forgets);
            if refused || calls == 1 << 12 || (alone && more == Ok(false)) {
                return calls;
            }
        }
    }
}

impl Session {
    /// The rest of a store left alone, taken to its end: the model's worker stops at
    /// 4,096 calls, which a merge into the oldest run of a large store passes, and the
    /// shipped worker has no such stop. Returns the calls.
    pub(super) fn rested(&mut self) -> u64 {
        let (mut calls, mut last) = (0, 1 << 12);
        while last == 1 << 12 && calls < 1 << 16 {
            last = self.left_alone(false);
            calls += last;
        }
        calls
    }
}

/// A worker's timers behind a call that was refused: the shipped one tries once more,
/// 5 s later. A seeded one never tries, and one tries again after every refusal.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Retry {
    Once,
    Never,
    Always,
}

impl Session {
    /// The worker's loop from a reply until `limit` ms pass with no request
    /// (`session.mjs`), on a clock that only its timers move. First the calls the debt
    /// owes. Behind them the rest, 250 ms: the calls of a store left alone, until one
    /// owes nothing more. Behind a call that was refused, or whose pool step was, no
    /// rest but one timer of 5 s: the allowance is read and one call made, which goes on
    /// as a rest where it is accepted, and behind whose refusal nothing more is armed.
    /// `at` runs as each timer fires. Returns each run of calls with its time.
    fn left_for(
        &mut self,
        limit: u64,
        retry: Retry,
        mut at: impl FnMut(&mut Self, u64),
    ) -> Vec<(u64, u64)> {
        let (mut clock, mut runs, mut alone, mut tried) = (0, Vec::new(), false, false);
        loop {
            let (mut calls, mut refused) = (0, false);
            while (self.debt.owed() || alone) && !refused && calls < 1 << 12 {
                let more = self.maintain();
                calls += 1;
                refused = more.is_err() || self.served.is_err();
                alone &= more == Ok(true);
            }
            runs.push((clock, calls));
            let again = match retry {
                Retry::Once => !tried,
                Retry::Never => false,
                Retry::Always => true,
            };
            // A rest behind the debt's calls, a retry behind a refusal, and nothing
            // behind the calls of a rest or of a retry that ended unrefused.
            let delay = match (refused, runs.len()) {
                (true, _) if again => 5_000,
                (false, 1) => 250,
                _ => return runs,
            };
            if clock + delay > limit {
                return runs;
            }
            (clock, alone, tried) = (clock + delay, true, tried || refused);
            at(self, clock);
        }
    }
}

/// The default maintenance slice, the most a call writes outside a freeze.
const SLICE: u64 = 32 * 1024;
/// The calls of one commit's wait that write less than a slice and pay a unit: a
/// freeze, and for each of two jobs the call that closes its run, its publication and
/// the take-backs of what it retired, which for a join are three runs. Nine are counted
/// where a wait holds a flush and the join behind it, in the fill of small entries.
const SPARE: u64 = 9;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Shape {
    /// Strict batches of 100 puts: rows with no index entry and no outbox change.
    Puts,
    /// The rows of the store's marks (§3), each with its three index entries and its
    /// outbox change: five entries a row, 500 in a batch of 100.
    Marks,
    /// Strict commits of one row.
    Rows,
    /// Relaxed batches of 100 rows.
    Relaxed,
    /// Relaxed batches of 1,000 puts of a 3-byte key and no value, which reach the
    /// bound on entries with little extent.
    Entries,
    /// Relaxed batches of four rows of 64 KiB, so records are all but the whole extent.
    Large,
    /// Strict batches of 100 new rows that also put again 20 rows of an earlier batch
    /// and delete 10 of its others, so the runs above the oldest owe merges down.
    Churn,
}

#[derive(Clone, Debug, Default)]
struct Fill {
    commits: u64,
    /// Commits that ran maintenance in their acknowledgement, under a bound of the logs.
    pressed: u64,
    /// The maintenance calls between one write's reply and the next write: the most, the
    /// 95th percentile and the median, and the most bytes they wrote.
    calls: u64,
    p95: u64,
    median: u64,
    wait: u64,
    /// The most a commit added to the log, and what the fill added and maintenance wrote.
    added: u64,
    log: u64,
    maintained: u64,
    /// The bytes written for each logical byte, in hundredths.
    written: u64,
    /// The caller's maintenance calls after the last write until nothing is owed.
    settle: u64,
    /// The commits that found the store at rest.
    rests: u64,
    /// The most calls behind a commit beyond one for each slice of its charge.
    spare: u64,
}

/// The keys and values of a row of the marks with its entries, in bytes: the row, a
/// 40-byte key in the time order of its thread under a 300-byte value; three index
/// entries, each a 17-byte key and no value; and the outbox change, a 9-byte key and no
/// value. 400 bytes, and 430 with a header for each entry: a store of them is the size
/// that the charge a phone's worker pays behind a batch states, 59 calls at 512,000
/// rows.
pub(super) const ROW: u64 = 340 + 3 * 17 + 9;

/// What a row of the marks commits beside itself. An index entry's key is its index,
/// the value indexed and the row: the value is scattered, as an index's keys are and a
/// thread's are not, so each batch lands across the whole of an index. The outbox
/// change is keyed in the order of the commits, as the rows are.
fn beside(row: u64) -> impl Iterator<Item = Operation> {
    let index = move |index: u8| {
        let scattered = (3 * row + u64::from(index) + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let key = [
            &[b'i' + index][..],
            &scattered.to_be_bytes(),
            &row.to_be_bytes(),
        ];
        Operation::Put(key.concat(), Vec::new())
    };
    let outbox = [&b"o"[..], &row.to_be_bytes()].concat();
    (0..3)
        .map(index)
        .chain([Operation::Put(outbox, Vec::new())])
}

pub(super) fn batch(shape: Shape, from: u64, rows: u64) -> Batch {
    let key = |row: u64| format!("{row:040}").into_bytes();
    let put = |row: u64| match shape {
        Shape::Entries => Operation::Put(row.to_be_bytes()[5..].to_vec(), Vec::new()),
        Shape::Large => Operation::Put(key(row), vec![row as u8; 64 << 10]),
        _ => Operation::Put(key(row), vec![row as u8; 300]),
    };
    // Batch `k` puts again rows 0 to 19 of batch `k / 2` and deletes ten of its rows from
    // 50 or from 60, so each of those is deleted once and by a later batch.
    let (earlier, turn) = (from / rows / 2 * rows, from / rows % 2);
    let churn = (0..20)
        .map(|row| put(earlier + row))
        .chain((0..10).map(|row| Operation::Delete(key(earlier + 50 + 10 * turn + row))))
        .filter(|_| shape == Shape::Churn && from > 0);
    let marks = (from..from + rows)
        .flat_map(beside)
        .filter(|_| shape == Shape::Marks);
    Batch::new((from..from + rows).map(put).chain(churn).chain(marks)).unwrap()
}

/// Fills an empty store to `rows` by commits sent back to back, and checks the wait of
/// each against its charge and what floated unpaid before it, less what floats behind
/// it: at the store's size, or `flat` at any size. Each size in
/// `marks` gets the counts of the fill so far.
fn fill(
    shape: Shape,
    rows: u64,
    seed: Seed,
    flat: bool,
    marks: &[u64],
) -> Result<Vec<Fill>, String> {
    let mut store = Session::open(seed, Options::default());
    let (size, durability, logical) = match shape {
        Shape::Puts | Shape::Churn => (100, Durability::Strict, 340),
        Shape::Marks => (100, Durability::Strict, ROW),
        Shape::Rows => (1, Durability::Strict, 340),
        Shape::Relaxed => (100, Durability::Relaxed, 340),
        Shape::Entries => (1000, Durability::Relaxed, 3),
        Shape::Large => (4, Durability::Relaxed, 40 + (64 << 10)),
    };
    let (mut fill, mut fills, mut waits) = (Fill::default(), Vec::new(), Vec::new());
    // The charge for a byte, as the store's size at its last rest sets it: read at the
    // first commit and at each commit that finds the store at rest.
    let (mut short, mut price) = (None, 0);
    // Counted: a call writes two thirds of a slice at least where it merges rows larger
    // than a slice, or drops the rows a later batch put again or deleted.
    let slice = match shape {
        Shape::Large | Shape::Churn => SLICE * 2 / 3,
        _ => SLICE,
    };
    let spare = SPARE;
    for from in (0..rows).step_by(size as usize) {
        let before = store.store.written();
        let (paid, rested) = (store.paid, store.debt.resting() || from == 0);
        let lent = store.debt.lent();
        fill.rests += u64::from(rested);
        match store.commit(&batch(shape, from, size), durability) {
            Ok(()) => {}
            Err(Refusal::Busy) => {
                return Err(format!("a write was refused as busy at {from} rows"))
            }
            Err(refusal) => return Err(refusal.to_string()),
        }
        let after = store.store.written();
        let took = (after.added - before.added).max(after.shared - before.shared);
        let held = store.sized;
        if rested {
            price = if flat { FLAT } else { rate(held) };
        }
        // What floated is at most the float of this price at two thirds of a bound.
        let lent = lent.min(price * THIRD / FLOAT);
        let charge = took * price + lent;
        let calls = store.own();
        let wait = store.store.written().maintained - after.maintained;
        let most = charge.div_ceil(slice) + spare;
        if wait >= charge + SLICE || calls > most {
            return Err(format!(
                "a commit that took {took} bytes of the bounds in a store of {held} was followed by {calls} calls and {wait} bytes, where its charge and the {lent} that floated allow {most} calls"
            ));
        }
        fill.spare = fill.spare.max(calls.saturating_sub(charge.div_ceil(slice)));
        // Where work is still owed after the calls, they paid the commit's whole charge
        // and what floated before it, but what floats behind it.
        let paid = store.paid - paid + store.debt.lent();
        if calls > 0 && !store.debt.resting() && paid < charge && short.is_none() {
            short = Some(format!(
                "a commit that took {took} bytes of the bounds in a store of {held} was followed by {calls} calls that paid {paid} bytes with work still owed and what floats, where its charge with what floated is {charge}"
            ));
        }
        waits.push(calls);
        fill.commits += 1;
        fill.calls = fill.calls.max(calls);
        fill.wait = fill.wait.max(wait);
        fill.added = fill.added.max(after.added - before.added);
        fill.pressed = store.store.backpressure_count();
        let pace = store.store.written();
        (fill.log, fill.maintained) = (pace.added, pace.maintained);
        if marks.contains(&(from + size)) {
            waits.sort_unstable();
            let at = |part: usize| waits[(waits.len() * part).div_ceil(100) - 1];
            (fill.p95, fill.median) = (at(95), at(50));
            fill.written = (fill.log + fill.maintained) * 100 / ((from + size) * logical);
            fills.push(fill.clone());
        }
    }
    if let Some(short) = short {
        return Err(short);
    }
    while store.maintain().map_err(|refusal| refusal.to_string())? {
        fill.settle += 1;
    }
    // What is in flight after the last write: one merge, of at most the rows the store
    // holds, a flush of both logs into the newest level and that level's merge into the
    // next, 96 MiB at the default targets, and the calls that write no row.
    let settled = (rows * (logical + 6) * 51 / 50 + (96 << 20)) / SLICE + 64;
    if fill.settle > settled {
        return Err(format!(
            "{fill:?}: the store owed more than {settled} calls"
        ));
    }
    let mut count = 0;
    let all = super::ALL;
    store
        .store
        .range(all, &mut |_, _| {
            count += 1;
            true
        })
        .map_err(|refusal| refusal.to_string())?;
    // A churned fill deleted ten rows in each batch but its first.
    let kept = match shape {
        Shape::Churn => rows - 10 * (rows / size - 1),
        _ => rows,
    };
    if count != kept {
        return Err(format!("the store holds {count} rows of {kept}"));
    }
    if fill.pressed != 0 {
        return Err(format!("{fill:?}: a write ran maintenance"));
    }
    fills.last_mut().unwrap().settle = fill.settle;
    Ok(fills)
}

/// One fill under the charge of a store's size, with its counts at each mark printed.
fn paced(shape: Shape, marks: &[u64]) -> Vec<Fill> {
    let started = std::time::Instant::now();
    let rows = *marks.last().unwrap();
    let fills = fill(shape, rows, Seed::Sound, false, marks).unwrap();
    for (fill, rows) in fills.iter().zip(marks) {
        println!("{shape:?} to {rows} rows: {fill:?}");
    }
    println!("{shape:?} to {rows} rows in {:?}", started.elapsed());
    fills
}

/// The law of even payment (W10), in counts at each mark, over strict batches of 100
/// puts, rows with no index entry: no commit of the fill waits for more calls than the
/// first of each pair in `stated`, 95 commits in 100 wait for no more than the second,
/// each asserted by itself, none is refused, and the fill writes no more for a logical
/// byte than the flat charge did by more than a tenth. The flat charge is counted
/// first, under its own law, in the same fill, and from 64,000 rows its 95th
/// percentile is over the second figure.
fn even(marks: &[u64], stated: &[(u64, u64)]) {
    let rows = *marks.last().unwrap();
    let flat = fill(Shape::Puts, rows, Seed::Flat, true, marks).unwrap();
    let sized = paced(Shape::Puts, marks);
    for (((flat, sized), rows), (most, p95)) in flat.iter().zip(&sized).zip(marks).zip(stated) {
        println!("the flat charge to {rows} rows: {flat:?}");
        assert!(
            sized.calls <= *most,
            "{rows} rows: the most is {}",
            sized.calls
        );
        assert!(sized.p95 <= *p95, "{rows} rows: the 95th is {}", sized.p95);
        assert!(*rows < 64_000 || flat.p95 > *p95, "{rows} rows: {flat:?}");
        assert!(
            sized.written * 10 <= flat.written * 11,
            "{rows} rows: {} hundredths of a byte written for a byte against {}",
            sized.written,
            flat.written
        );
    }
}

#[test]
#[ignore = "hourly"]
fn writes_sent_back_to_back_are_slowed_and_not_refused() {
    for shape in [Shape::Rows, Shape::Relaxed] {
        paced(shape, &[8_000, 64_000]);
    }
    // A debt charged by extent alone is refused at 1,845,000 of these rows.
    paced(Shape::Entries, &[64_000, 512_000]);
}

/// Values of 64 KiB, at the bytes of 64,000 rows of 340, and a fill whose batches put
/// again and delete earlier rows: neither is refused, and each wait is its charge. The
/// churned fill goes to 6,400 rows here and to 64,000 hourly.
#[test]
fn large_values_and_churned_rows_are_slowed_and_not_refused() {
    paced(Shape::Large, &[332]);
    paced(Shape::Churn, &[6_400]);
}

#[test]
#[ignore = "hourly: churned rows through 64,000"]
fn hourly_churned_rows_are_slowed_and_not_refused_through_64_000_rows() {
    paced(Shape::Churn, &[6_400, 64_000]);
}

#[test]
#[ignore = "hourly"]
fn hourly_large_values_and_churned_rows_are_slowed_and_not_refused() {
    // The bytes of 512,000 rows of 340, and a store that grows tenfold under churn.
    paced(Shape::Large, &[2_656]);
    paced(Shape::Churn, &[100_000, 1_000_000]);
}

#[test]
fn seeded_debt_that_reads_its_charge_once_is_refused() {
    let refused = refused(Shape::Puts, Seed::RateOnce);
    println!("a charge read at the first commit alone: {refused}");
    assert!(refused.contains("with work still owed"), "{refused}");
}

#[test]
fn no_commit_waits_for_more_than_its_charge_at_the_stores_size() {
    even(&[8_000], &[(13, 12)]);
}

#[test]
#[ignore = "hourly: the law of even payment at 8,000 and 64,000 rows of one fill"]
fn hourly_no_commit_waits_for_more_than_its_charge_through_64_000_rows() {
    even(&[8_000, 64_000], &[(13, 12), (18, 14)]);
}

#[test]
#[ignore = "hourly"]
fn hourly_no_commit_waits_for_more_than_its_charge_at_the_stores_size() {
    // The fill goes on past its last mark, so that the merge into the oldest run that
    // begins near 970,000 rows is finished.
    even(
        &[64_000, 512_000, 1_000_000, 1_100_000],
        &[(18, 14), (35, 26), (54, 40), (56, 44)],
    );
}

#[test]
#[ignore = "hourly"]
fn hourly_writes_sent_back_to_back_are_slowed_and_not_refused() {
    for shape in [Shape::Rows, Shape::Relaxed] {
        paced(shape, &[512_000, 1_000_000, 1_100_000]);
    }
    paced(Shape::Entries, &[2_000_000]);
}

fn refused(shape: Shape, seed: Seed) -> String {
    fill(shape, 64_000, seed, false, &[64_000]).unwrap_err()
}

#[test]
fn seeded_debt_that_charges_nothing_is_refused() {
    let refused = refused(Shape::Puts, Seed::PaysNothing);
    println!("a debt that charges nothing: {refused}");
    assert!(refused.contains("a write was refused"), "{refused}");
}

#[test]
fn seeded_debt_that_pays_all_that_is_owed_is_refused() {
    let refused = refused(Shape::Puts, Seed::PaysAll);
    assert!(refused.contains("was followed by"), "{refused}");
}

#[test]
fn seeded_debt_that_charges_a_small_store_as_a_large_one_is_refused() {
    let refused = refused(Shape::Puts, Seed::Flat);
    println!("the flat charge under the law of a store's size: {refused}");
    assert!(refused.contains("was followed by"), "{refused}");
}

#[test]
fn seeded_debt_that_charges_by_extent_alone_is_refused() {
    let refused = fill(
        Shape::Entries,
        2_000_000,
        Seed::ByExtent,
        false,
        &[2_000_000],
    )
    .unwrap_err();
    println!("a debt charged by extent alone, under the bound on entries: {refused}");
    assert!(refused.contains("a write was refused"), "{refused}");
}

/// A store whose flush is owed and whose logs are under two thirds of their bound, with
/// a debt for it, under an allowance that falls to nothing after the open. The store
/// reads the fall when a commit passes the figure it had, and its flush is then refused
/// as full. Once the origin states no allowance, the calls after the next commit are
/// returned.
fn refused_call(seed: Seed, page: bool) -> Result<u64, String> {
    let mut store = Session::over(seed, Options::default(), Some(7 << 19), FILES);
    store.allowance.set(Some(0));
    let (strict, mut from) = (Durability::Strict, 0);
    while store.commit(&batch(Shape::Puts, from, 100), strict).is_ok() {
        from += 100;
    }
    let held = store.store.written().held;
    if !store.debt.owed() || 3 * held > 2 * exact_store_web::Pace::FULL || from < 3_100 {
        return Err(format!(
            "{from} rows left no debt, no flush owed or the logs near a bound"
        ));
    }
    if store.maintain() != Err(Refusal::Full) {
        return Err("a flush the allowance does not hold was not refused as full".into());
    }
    if store.debt.state(usize::MAX) != 0 {
        return Err("the worker would call again after a refused call".into());
    }
    store.allowance.set(None);
    // A maintenance request that is accepted pays the debt like any call: the worker's
    // own calls go on after its reply.
    if page && (store.maintain() != Ok(true) || !store.debt.owed()) {
        return Err("an accepted maintenance request left the worker stopped".into());
    }
    let commit = store.commit(&batch(Shape::Puts, from, 100), strict);
    commit.map_err(|refusal| refusal.to_string())?;
    match store.own() {
        0 => Err("the commit after a refused call was charged nothing, with a flush owed".into()),
        calls => Ok(calls),
    }
}

#[test]
fn a_refused_maintenance_call_leaves_its_work_owed() {
    let calls = refused_call(Seed::Sound, false).unwrap();
    println!("calls after the commit that follows a refused call: {calls}");
    refused_call(Seed::Sound, true).unwrap();
}

#[test]
fn seeded_debt_that_stays_stopped_after_an_accepted_call_is_refused() {
    let refused = refused_call(Seed::StaysStopped, true).unwrap_err();
    assert!(refused.contains("left the worker stopped"), "{refused}");
}

/// Work in flight ends at a refused call and at a pool step with no file free: the
/// worker asks the module before each call, and a seeded debt still says 2.
#[test]
fn seeded_debt_that_flies_on_behind_a_refused_call_or_step_is_refused() {
    let refused = refused_call(Seed::FliesOn, false).unwrap_err();
    assert!(refused.contains("call again after a refused"), "{refused}");
    let refused = refused_with_no_file(Seed::FliesOn).unwrap_err();
    assert!(refused.contains("no request and no file free"), "{refused}");
}

#[test]
fn seeded_debt_that_rests_after_a_refused_call_is_refused() {
    let refused = refused_call(Seed::RefusalRests, false).unwrap_err();
    assert!(refused.contains("was charged nothing"), "{refused}");
}

/// A store closed with its logs at their bound and a flush unfinished, and opened again.
/// The commits sent before one is accepted, by a caller that posts no maintenance.
fn reopened_over_the_bound(seed: Seed, empty: bool) -> Result<u64, String> {
    let mut store = Session::open(seed, Options::default());
    let relaxed = Durability::Relaxed;
    let mut from = 0;
    // No call of the worker's own: the logs fill until a commit is refused.
    while store
        .store
        .commit(&batch(Shape::Relaxed, from, 100), relaxed)
        .is_ok()
    {
        store
            .pool
            .serve(true, &mut store.store, 1, |_| Ok(()))
            .unwrap();
        from += 100;
    }
    let mut store = store.reopen();
    for sent in 1..=1_000 {
        match store.commit(&batch(Shape::Relaxed, from, 100), relaxed) {
            Ok(()) if sent > 2 => return Err(format!("the commit was sent {sent} times")),
            Ok(()) => return Ok(sent),
            Err(Refusal::Busy) => {}
            Err(refusal) => return Err(refusal.to_string()),
        };
        // An empty strict commit over the bound is accepted and makes no room.
        if empty {
            let flush = store.commit(&Batch::new([]).unwrap(), Durability::Strict);
            flush.map_err(|refusal| refusal.to_string())?;
        }
        store.own();
    }
    Err("the commit was never accepted".into())
}

#[test]
fn a_commit_refused_at_a_bound_of_the_logs_is_accepted_when_sent_again() {
    assert_eq!(reopened_over_the_bound(Seed::Sound, false), Ok(2));
    assert_eq!(reopened_over_the_bound(Seed::Sound, true), Ok(2));
}

#[test]
fn seeded_debt_that_an_accepted_commit_clears_is_refused() {
    let refused = reopened_over_the_bound(Seed::CommitClears, true).unwrap_err();
    println!("a refused commit's charge cleared by the empty strict commit behind it: {refused}");
    assert!(refused.contains("was sent"), "{refused}");
}

#[test]
fn seeded_debt_that_owes_nothing_for_a_refused_commit_is_refused() {
    let refused = reopened_over_the_bound(Seed::BusyOwesNothing, false).unwrap_err();
    println!("a store opened over its bound, its refused commit owing nothing: {refused}");
    assert!(refused.contains("never accepted"), "{refused}");
}

/// A store over a pool of two files, which hold its two logs: no call can hand out the
/// file its flush writes, since no pool file is free and none is finished. The worker
/// makes every call here as it does, with its pool step. A commit refused at the bound
/// of the logs is then followed by calls that write nothing: they end within the charge
/// of a flush, a unit a call, and the commit sent again is answered.
fn refused_with_no_file(seed: Seed) -> Result<u64, String> {
    let mut store = Session::over(seed, Options::default(), None, 2);
    let (relaxed, mut from) = (Durability::Relaxed, 0);
    while store.commit(&batch(Shape::Relaxed, from, 100), relaxed) == Ok(()) {
        store.own();
        from += 100;
    }
    let (calls, most) = (store.own(), rate(store.pool.held()) * THIRD / UNIT as u64);
    if store.served != Err(Refusal::Busy) || from < 6_000 {
        return Err(format!("{from} rows: the pool had a file free"));
    }
    if store.debt.state(usize::MAX) == 2 {
        return Err("the worker would call on with no request and no file free".into());
    }
    if store.commit(&batch(Shape::Relaxed, from, 100), relaxed) != Err(Refusal::Busy) {
        return Err("the store did not wait for a file".into());
    }
    if calls == 0 || calls > most {
        return Err(format!(
            "a refused commit was followed by {calls} calls, where a flush's charge is {most} units"
        ));
    }
    Ok(calls)
}

#[test]
fn a_refused_commit_owes_no_more_calls_than_a_flushes_charge() {
    let calls = refused_with_no_file(Seed::Sound).unwrap();
    println!("calls after a commit refused while the store waits for a file: {calls}");
}

#[test]
fn seeded_debt_that_owes_calls_while_the_logs_are_near_a_bound_is_refused() {
    let refused = refused_with_no_file(Seed::BusyOwesAll).unwrap_err();
    assert!(
        refused.contains("was followed by 1048576 calls"),
        "{refused}"
    );
}

/// A store whose freeze is owed on an origin with no room for a pool file's unit, so its
/// flush waits for a file that every hand-out is refused. The worker's calls behind each
/// commit and once it is left alone, and the file calls a second rest would make; then
/// the origin has room, and the store settles behind the next commit.
fn out_of_room(seed: Seed, forgets: bool) -> Result<(u64, u64), String> {
    let mut store = Session::open(seed, Options::default());
    store.room(false);
    let strict = Durability::Strict;
    let put = |store: &mut Session, from| {
        let commit = store.commit(&batch(Shape::Puts, from, 100), strict);
        commit.map_err(|refusal| refusal.to_string())
    };
    // 6,400 rows are more than the 2 MiB of records at which a store at rest is charged.
    for from in (0..6_400).step_by(100) {
        put(&mut store, from)?;
        let calls = if from < 6_300 {
            store.own()
        } else {
            store.left_alone(forgets)
        };
        // Two at most: one empties the pool file a refused hand-out chose, and the next
        // is refused its unit.
        if calls > 2 {
            return Err(format!(
                "a commit on an origin with no room for a pool file was followed by {calls} calls of the worker's own"
            ));
        }
    }
    if store.served != Err(Refusal::Full) || store.store.maintain() != Ok(true) {
        return Err("the store did not wait for a file the origin refused".into());
    }
    let (calls, stopped) = (store.file_calls(), store.debt.owed());
    if stopped {
        return Err("the worker would call again with no request".into());
    }
    store.room(true);
    put(&mut store, 6_400)?;
    let settled = store.left_alone(forgets);
    if store.maintain() != Ok(false) {
        return Err(format!(
            "{settled} calls left work owed once the origin had room"
        ));
    }
    Ok((settled, calls))
}

#[test]
fn a_refused_pool_step_is_the_last_call_of_a_store_left_alone() {
    let (settled, calls) = out_of_room(Seed::Sound, false).unwrap();
    println!("an origin with no room for a pool file: one call behind each commit, {calls} file calls in all, and {settled} calls once it had room");
}

#[test]
fn seeded_debt_that_drops_a_refused_pool_step_is_refused() {
    let refused = out_of_room(Seed::StepDropped, false).unwrap_err();
    println!("a debt that drops a refused pool step: {refused}");
    assert!(refused.contains("was followed by"), "{refused}");
}

#[test]
fn seeded_worker_that_drops_a_refused_pool_step_is_refused() {
    let refused = out_of_room(Seed::Sound, true).unwrap_err();
    println!("a worker left alone that drops a refused pool step: {refused}");
    assert!(refused.contains("was followed by 4096 calls"), "{refused}");
}

/// A store at rest whose logs hold half of a bound, sent a batch of more than the other
/// half: the times the commit is sent before it is accepted, by a caller that posts no
/// maintenance and sends it again as soon as it is answered.
fn refused_for_its_size(seed: Seed, shape: Shape) -> Result<u64, String> {
    let mut store = Session::open(seed, Options::default());
    let relaxed = Durability::Relaxed;
    // An open takes no pool step: the calls of a new store left alone hand out the two
    // files asked for ahead, one in each.
    if store.left_alone(false) != 2 || !store.debt.resting() {
        return Err("a new store left alone was not at rest in two calls".into());
    }
    // 4,500 rows are 1.5 MiB of records, and 13,000 entries are over half of 24,576.
    let (rows, size) = match shape {
        Shape::Entries => (13_000, 1_000),
        _ => (4_500, 100),
    };
    for from in (0..rows).step_by(size as usize) {
        let commit = store.commit(&batch(shape, from, size), relaxed);
        commit.map_err(|refusal| refusal.to_string())?;
        if store.own() != 0 {
            return Err("a store at rest under two thirds of a bound was charged".into());
        }
    }
    let large = batch(shape, rows, rows + size);
    for sent in 1..=64 {
        match store.commit(&large, relaxed) {
            Ok(()) => return Ok(sent),
            Err(Refusal::Busy) => store.own(),
            Err(refusal) => return Err(refusal.to_string()),
        };
    }
    Err("a commit refused for its own size was sent 64 times and not accepted".into())
}

#[test]
fn a_commit_refused_for_its_own_size_is_accepted_when_sent_again() {
    for shape in [Shape::Relaxed, Shape::Entries] {
        let sent = refused_for_its_size(Seed::Sound, shape).unwrap();
        println!("{shape:?}: a commit of more than half of a bound, over logs that hold half, was sent {sent} times");
        assert!(sent <= 2, "{shape:?}: sent {sent} times");
    }
}

#[test]
fn seeded_debt_that_owes_nothing_for_a_commit_refused_for_its_size_is_refused() {
    for shape in [Shape::Relaxed, Shape::Entries] {
        let refused = refused_for_its_size(Seed::OwnSizeOwesNothing, shape);
        println!("{shape:?}: a commit refused for its own size that owes nothing: {refused:?}");
        assert!(!matches!(refused, Ok(sent) if sent <= 2), "{refused:?}");
    }
}

/// A store closed with its logs at nine tenths of the bound on records and opened again,
/// with no request posted. The worker's calls behind the open's reply, with no rest:
/// they begin at once and leave the logs under two thirds of the bound within a flush's
/// charge. A commit posted with the open is accepted, as it was.
fn opened_past_two_thirds(seed: Seed, commit: bool) -> Result<u64, String> {
    let full = exact_store_web::Pace::FULL;
    let mut store = Session::open(seed, Options::default());
    let (relaxed, mut from) = (Durability::Relaxed, 0);
    while 10 * store.store.written().held < 9 * full {
        let commit = store
            .store
            .commit(&batch(Shape::Relaxed, from, 100), relaxed);
        commit.map_err(|refusal| refusal.to_string())?;
        let step = store.pool.serve(true, &mut store.store, 1, |_| Ok(()));
        step.map_err(|refusal| refusal.to_string())?;
        from += 100;
    }
    let mut store = store.reopen();
    if commit {
        let commit = store.commit(&batch(Shape::Relaxed, from, 100), relaxed);
        commit.map_err(|refusal| format!("the commit posted with the open: {refusal}"))?;
    }
    let (calls, held) = (store.own(), store.store.written().held);
    let most = rate(store.pool.held()) * THIRD / UNIT as u64;
    if calls == 0 {
        return Err(format!(
            "a store opened with {from} rows in its logs, past two thirds of a bound, was followed by no call until its rest"
        ));
    }
    if 3 * held > 2 * full || calls > most {
        return Err(format!(
            "{calls} calls behind an open left the logs at {held} of {full}, where a flush is {most} units"
        ));
    }
    Ok(calls)
}

#[test]
fn the_workers_calls_begin_at_an_opens_reply_where_its_logs_are_past_two_thirds() {
    for commit in [false, true] {
        let calls = opened_past_two_thirds(Seed::Sound, commit).unwrap();
        println!("an open at nine tenths of the bound on records (a commit with it: {commit}): {calls} calls, and under two thirds");
    }
}

#[test]
fn seeded_debt_that_owes_nothing_at_an_open_is_refused() {
    let refused = opened_past_two_thirds(Seed::OpenOwesNothing, false).unwrap_err();
    println!("a worker that waits for its rest: {refused}");
    assert!(refused.contains("no call until its rest"), "{refused}");
}

/// The law of an open of a settled store (W10): no call of the worker's own and no file
/// call behind its reply, at any size.
#[test]
fn an_open_of_a_settled_store_is_followed_by_no_call() {
    for rows in [800, 6_400] {
        let mut store = Session::open(Seed::Sound, Options::default());
        for from in (0..rows).step_by(100) {
            store
                .commit(&batch(Shape::Puts, from, 100), Durability::Strict)
                .unwrap();
            store.own();
        }
        store.left_alone(false);
        let mut store = store.reopen();
        let files = store.file_calls();
        let calls = store.own();
        println!("{rows} rows, settled and opened: {calls} calls of the worker's own");
        assert_eq!(
            (calls, store.file_calls() - files, store.debt.owed()),
            (0, 0, false)
        );
    }
}

/// A store whose freeze is owed, with a debt, on an origin that loses its room: for a
/// pool file's unit (`unit`), or by an allowance of nothing, which the store reads before
/// its freeze. The worker's call is refused and the store is left alone for 30 s. Where
/// the room `returns` before the 5 s have passed the retry settles the store with no
/// request; where it does not, the retry is the one call and nothing follows it. On an
/// origin with no room for a unit it is two: the first empties the pool file the refused
/// hand-out chose, and the second is refused its unit.
fn refused_and_left_alone(retry: Retry, unit: bool, returns: bool) -> Result<u64, String> {
    let roomy = Some(1 << 40);
    let mut store = Session::over(Seed::Sound, Options::default(), roomy, FILES);
    for from in (0..3_300).step_by(100) {
        let commit = store.commit(&batch(Shape::Puts, from, 100), Durability::Strict);
        commit.map_err(|refusal| refusal.to_string())?;
    }
    let room = |store: &Session, room: bool| match unit {
        true => store.room(room),
        false => store.allowance.set(if room { roomy } else { Some(0) }),
    };
    room(&store, false);
    let runs = store.left_for(30_000, retry, |store, clock| {
        if returns && clock == 5_000 {
            room(store, true);
        }
    });
    let refused = match unit {
        true => store.served.is_err(),
        false => store.store.maintain() == Err(Refusal::Full),
    };
    let (first, after) = (runs[0].1, runs[1..].iter().map(|run| run.1).sum::<u64>());
    if first == 0 || first > 2 || (!returns && !refused) {
        return Err(format!("no call was refused for room: {runs:?}"));
    }
    if returns {
        room(&store, true);
        return match store.maintain() {
            Ok(false) if runs.len() == 2 => Ok(after),
            _ => Err(format!(
                "a store refused for room and left alone 30 s stayed unsettled though its room returned: {runs:?}"
            )),
        };
    }
    if runs.len() != 2 || runs[1].0 != 5_000 || after == 0 || after > 1 + u64::from(unit) {
        return Err(format!(
            "an origin with no room was called {after} times in 30 s behind the refusal: {runs:?}"
        ));
    }
    Ok(after)
}

#[test]
fn one_call_is_tried_again_five_seconds_behind_a_refused_one() {
    for unit in [true, false] {
        let settled = refused_and_left_alone(Retry::Once, unit, true).unwrap();
        let again = refused_and_left_alone(Retry::Once, unit, false).unwrap();
        println!("a refused call (a pool file's unit: {unit}): {settled} calls settle the store once room returned, and {again} is made where it did not");
    }
}

#[test]
fn seeded_workers_that_never_try_again_or_try_for_ever_are_refused() {
    for unit in [true, false] {
        let never = refused_and_left_alone(Retry::Never, unit, true).unwrap_err();
        let always = refused_and_left_alone(Retry::Always, unit, false).unwrap_err();
        println!("no retry: {never}\nretries without end: {always}");
        assert!(never.contains("stayed unsettled"), "{never}");
        let calls = if unit { 12 } else { 6 };
        assert!(
            always.contains(&format!("called {calls} times in 30 s")),
            "{always}"
        );
    }
}
