//! The pace of maintenance (LLP 1172.026.004 §5): writes sent back to back, with no
//! maintenance request from the caller, are slowed by the debt and not refused, and none
//! waits for more calls than its charge at the store's size. The worker's loop is
//! modelled here as it is written in `session.mjs`: after a commit's reply, maintenance
//! calls while the session's debt is owed, then the next write.
use crate::debt::{rate, Debt, Seed, FLAT, THIRD};
use crate::pool::{Pool, FILES, PIECE, UNIT};
use exact_store_api::{Batch, Durability, Epoch, Operation, Refusal, Store, StoreDirectory};
use exact_store_files::{FileLayer, FileNumber, Refusal as FileRefusal};
use exact_store_web::{Host, Options, WebDirectory, WebStore};
use std::{cell::Cell, cell::RefCell, path::Path, rc::Rc};

/// The worker's fixed names as files in memory. The crash model's disk holds 16 MiB a
/// file, which a store of 64,000 rows passes.
#[derive(Clone, Default)]
struct Names(Rc<RefCell<[Vec<u8>; FILES + 2]>>);

impl FileLayer for Names {
    fn len(&mut self, file: FileNumber) -> Result<u64, FileRefusal> {
        Ok(self.0.borrow()[file as usize].len() as u64)
    }

    fn read(&mut self, file: FileNumber, at: u64, out: &mut [u8]) -> Result<(), FileRefusal> {
        let files = self.0.borrow();
        let bytes = files[file as usize].get(at as usize..at as usize + out.len());
        out.copy_from_slice(bytes.ok_or(FileRefusal::ShortRead)?);
        Ok(())
    }

    fn write(&mut self, file: FileNumber, at: u64, bytes: &[u8]) -> Result<(), FileRefusal> {
        let (file, at) = (&mut self.0.borrow_mut()[file as usize], at as usize);
        file.resize(file.len().max(at + bytes.len()), 0);
        file[at..at + bytes.len()].copy_from_slice(bytes);
        Ok(())
    }

    fn truncate(&mut self, file: FileNumber, length: u64) -> Result<(), FileRefusal> {
        self.0.borrow_mut()[file as usize].resize(length as usize, 0);
        Ok(())
    }

    fn flush(&mut self, _: FileNumber) -> Result<(), FileRefusal> {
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
struct Session {
    pool: Pool<Names>,
    directory: WebDirectory<Origin>,
    allowance: Rc<Cell<Option<u64>>>,
    store: WebStore<Pool<Names>>,
    debt: Debt,
}

impl Session {
    fn open(seed: Seed, options: Options) -> Self {
        let pool = Pool::new(Names::default(), PIECE);
        let allowance = Rc::new(Cell::new(None));
        let origin = Origin(pool.clone(), allowance.clone());
        let directory = WebDirectory::with_options(origin, options).unwrap();
        let (store, _) = pool.open(&directory, FILES, 1, 1).unwrap();
        let mut debt = Debt::default();
        debt.seed = seed;
        Self {
            pool,
            directory,
            allowance,
            store,
            debt,
        }
    }

    /// A close and an open of the same files, as a worker started again: a new debt.
    fn reopen(self) -> Self {
        let seed = self.debt.seed;
        self.directory.close(self.store).unwrap();
        let (store, _) = self.pool.open(&self.directory, FILES, 1, 1).unwrap();
        let mut debt = Debt::default();
        debt.seed = seed;
        Self {
            store,
            debt,
            ..self
        }
    }

    fn commit(&mut self, batch: &Batch, durability: Durability) -> Result<(), Refusal> {
        let result = self.store.commit(batch, durability);
        match result {
            Ok(()) => self.debt.charge(self.store.written(), self.pool.held()),
            Err(Refusal::Busy) => self.debt.refuse(self.store.written(), self.pool.held()),
            Err(_) => {}
        }
        self.pool
            .serve(result.is_ok(), &mut self.store, 1, |_| Ok(()))?;
        result
    }

    fn maintain(&mut self) -> Result<bool, Refusal> {
        let result = self.store.maintain();
        let owed = self
            .pool
            .serve(result.is_ok(), &mut self.store, 1, WebStore::claim);
        let more = result.map(|more| more || owed == Ok(true));
        self.debt
            .pay(self.store.written(), more.as_ref().ok().copied());
        more
    }

    /// The worker's own calls after a reply: while the debt is owed. A refused one is
    /// its last until the next commit.
    fn own(&mut self) -> u64 {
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
}

/// The default maintenance slice, the most a call writes outside a freeze.
const SLICE: u64 = 32 * 1024;
/// The calls of one commit's wait that write less than a slice and pay a unit: a
/// take-back, a freeze, the start of a merge and each job's publication.
const SPARE: u64 = 6;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape {
    /// Strict batches of 100 rows.
    Batches,
    /// Strict commits of one row.
    Rows,
    /// Relaxed batches of 100 rows.
    Relaxed,
    /// Relaxed batches of 1,000 puts of a 3-byte key and no value, which reach the
    /// bound on entries with little extent.
    Entries,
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
}

fn batch(shape: Shape, from: u64, rows: u64) -> Batch {
    let put = |row: u64| match shape {
        Shape::Entries => Operation::Put(row.to_be_bytes()[5..].to_vec(), Vec::new()),
        _ => Operation::Put(format!("{row:040}").into_bytes(), vec![row as u8; 300]),
    };
    Batch::new((from..from + rows).map(put)).unwrap()
}

/// Fills an empty store to `rows` by commits sent back to back, and checks the wait of
/// each against its charge: at the store's size, or `flat` at any size. Each size in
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
        Shape::Batches => (100, Durability::Strict, 340),
        Shape::Rows => (1, Durability::Strict, 340),
        Shape::Relaxed => (100, Durability::Relaxed, 340),
        Shape::Entries => (1000, Durability::Relaxed, 3),
    };
    let (mut fill, mut fills, mut waits, mut held) = (Fill::default(), Vec::new(), Vec::new(), 0);
    for from in (0..rows).step_by(size as usize) {
        let before = store.store.written();
        match store.commit(&batch(shape, from, size), durability) {
            Ok(()) => {}
            Err(Refusal::Busy) => {
                return Err(format!("a write was refused as busy at {from} rows"))
            }
            Err(refusal) => return Err(refusal.to_string()),
        }
        let after = store.store.written();
        let took = (after.added - before.added).max(after.shared - before.shared);
        // The charge is read where the store rests, so the most its files held bounds it.
        held = store.pool.held().max(held);
        let charge = took * if flat { FLAT } else { rate(held) };
        let calls = store.own();
        let wait = store.store.written().maintained - after.maintained;
        if wait >= charge + SLICE || calls > charge.div_ceil(SLICE) + SPARE {
            return Err(format!(
                "a commit that took {took} bytes of the bounds in a store of {held} was followed by {calls} calls and {wait} bytes, where its charge allows {} calls",
                charge.div_ceil(SLICE) + SPARE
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
    while store.maintain().map_err(|refusal| refusal.to_string())? {
        fill.settle += 1;
    }
    // What is in flight after the last write: one merge, of at most the rows the store
    // holds, a flush of both logs into the newest level and that level's merge into the
    // next, 96 MiB at the default targets, and the calls that write no row.
    let settled = (rows * 346 * 51 / 50 + (96 << 20)) / SLICE + 64;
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
    if count != rows {
        return Err(format!("the store holds {count} rows of {rows}"));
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

/// The law of even payment (W10), in counts at each mark: no commit of the fill waits
/// for more calls than `most`, none is refused, and the fill writes no more for a
/// logical byte than the flat charge did by more than a tenth. The flat charge is
/// counted first, under its own law, in the same fill.
fn even(marks: &[u64], most: &[u64]) {
    let rows = *marks.last().unwrap();
    let flat = fill(Shape::Batches, rows, Seed::Flat, true, marks).unwrap();
    let sized = paced(Shape::Batches, marks);
    for (((flat, sized), rows), most) in flat.iter().zip(&sized).zip(marks).zip(most) {
        println!("the flat charge to {rows} rows: {flat:?}");
        assert!(
            sized.calls <= *most && sized.p95 <= *most,
            "{rows} rows: {sized:?} waits more than {most} calls"
        );
        assert!(
            sized.written * 10 <= flat.written * 11,
            "{rows} rows: {} hundredths of a byte written for a byte against {}",
            sized.written,
            flat.written
        );
    }
}

#[test]
fn writes_sent_back_to_back_are_slowed_and_not_refused() {
    for shape in [Shape::Rows, Shape::Relaxed] {
        paced(shape, &[8_000, 64_000]);
    }
    // A debt charged by extent alone is refused at 92,000 of these rows.
    paced(Shape::Entries, &[64_000, 512_000]);
}

#[test]
fn no_commit_waits_for_more_than_its_charge_at_the_stores_size() {
    even(&[8_000, 64_000], &[17, 18]);
}

#[test]
#[ignore = "hourly"]
fn hourly_no_commit_waits_for_more_than_its_charge_at_the_stores_size() {
    // The fill goes on past its last mark, so that the merge into the oldest run that
    // begins near 970,000 rows is finished.
    even(&[64_000, 512_000, 1_000_000, 1_100_000], &[18, 34, 52, 56]);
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
    let refused = refused(Shape::Batches, Seed::PaysNothing);
    println!("a debt that charges nothing: {refused}");
    assert!(refused.contains("a write was refused"), "{refused}");
}

#[test]
fn seeded_debt_that_pays_all_that_is_owed_is_refused() {
    let refused = refused(Shape::Batches, Seed::PaysAll);
    assert!(refused.contains("was followed by"), "{refused}");
}

#[test]
fn seeded_debt_that_charges_a_small_store_as_a_large_one_is_refused() {
    let refused = refused(Shape::Batches, Seed::Flat);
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
fn refused_call(seed: Seed) -> Result<u64, String> {
    let pool = Pool::new(Names::default(), PIECE);
    let allowance = Rc::new(Cell::new(Some(7 << 19)));
    let directory = WebDirectory::new(Origin(pool.clone(), allowance.clone()));
    let (store, _) = pool.open(&directory, FILES, 1, 1).unwrap();
    let mut store = Session {
        pool,
        directory,
        allowance,
        store,
        debt: Debt::default(),
    };
    store.debt.seed = seed;
    store.allowance.set(Some(0));
    let (strict, mut from) = (Durability::Strict, 0);
    while store
        .commit(&batch(Shape::Batches, from, 100), strict)
        .is_ok()
    {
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
    if store.debt.owed() {
        return Err("the worker would call again after a refused call".into());
    }
    store.allowance.set(None);
    let commit = store.commit(&batch(Shape::Batches, from, 100), strict);
    commit.map_err(|refusal| refusal.to_string())?;
    match store.own() {
        0 => Err("the commit after a refused call was charged nothing, with a flush owed".into()),
        calls => Ok(calls),
    }
}

#[test]
fn a_refused_maintenance_call_leaves_its_work_owed() {
    let calls = refused_call(Seed::Sound).unwrap();
    println!("calls after the commit that follows a refused call: {calls}");
}

#[test]
fn seeded_debt_that_rests_after_a_refused_call_is_refused() {
    let refused = refused_call(Seed::RefusalRests).unwrap_err();
    assert!(refused.contains("was charged nothing"), "{refused}");
}

/// A store closed with its logs at their bound and a flush unfinished, and opened again.
/// The commits sent before one is accepted, by a caller that posts no maintenance.
fn reopened_over_the_bound(seed: Seed) -> Result<u64, String> {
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
            Err(Refusal::Busy) => store.own(),
            Err(refusal) => return Err(refusal.to_string()),
        };
    }
    Err("the commit was never accepted".into())
}

#[test]
fn a_commit_refused_at_a_bound_of_the_logs_is_accepted_when_sent_again() {
    assert_eq!(reopened_over_the_bound(Seed::Sound), Ok(2));
}

#[test]
fn seeded_debt_that_owes_nothing_for_a_refused_commit_is_refused() {
    let refused = reopened_over_the_bound(Seed::BusyOwesNothing).unwrap_err();
    println!("a store opened over its bound, its refused commit owing nothing: {refused}");
    assert!(refused.contains("never accepted"), "{refused}");
}

/// A store whose pool takes no step, as one with no pool file free: its freeze waits for
/// a file that no call hands out. A commit refused at the bound of the logs is then
/// followed by calls that write nothing: they end within the charge of a flush, a unit
/// a call.
fn refused_with_no_file(seed: Seed) -> Result<u64, String> {
    let mut store = Session::open(seed, Options::default());
    let (relaxed, mut from) = (Durability::Relaxed, 0);
    let mut commit = |store: &mut Session, from| {
        let result = store
            .store
            .commit(&batch(Shape::Relaxed, from, 100), relaxed);
        // The commits before the refused one are charged nothing, as before an open.
        if result.is_err() {
            store.debt.refuse(store.store.written(), store.pool.held());
        }
        result
    };
    while commit(&mut store, from).is_ok() {
        from += 100;
    }
    let (mut calls, most) = (0, rate(store.pool.held()) * THIRD / UNIT as u64);
    while store.debt.owed() && calls < 1 << 20 {
        let more = store.store.maintain();
        let pace = store.store.written();
        store.debt.pay(pace, more.as_ref().ok().copied());
        calls += 1;
    }
    if commit(&mut store, from) != Err(Refusal::Busy) {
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
