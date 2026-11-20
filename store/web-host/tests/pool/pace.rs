//! The pace of maintenance (LLP 1172.026.004 §5): writes sent back to back, with no
//! maintenance request from the caller, are slowed by the debt and not refused. The
//! worker's loop is modelled here as it is written in `session.mjs`: after a commit's
//! reply, maintenance calls while the session's debt is owed, then the next write.
use crate::debt::{Debt, Seed, CHARGE};
use crate::pool::{Pool, FILES, PIECE, UNIT};
use exact_store_api::{Batch, Durability, Epoch, Operation, Refusal, Store};
use exact_store_files::{FileLayer, FileNumber, Refusal as FileRefusal};
use exact_store_web::{Host, WebDirectory, WebStore};
use std::{cell::RefCell, path::Path, rc::Rc};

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

struct Origin(Pool<Names>);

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
        None
    }
}

/// The module's session: the store over the pool, one pool step after each accepted
/// call, and the debt.
struct Session {
    pool: Pool<Names>,
    store: WebStore<Pool<Names>>,
    debt: Debt,
}

impl Session {
    fn open(seed: Seed) -> Self {
        let pool = Pool::new(Names::default(), PIECE);
        let directory = WebDirectory::new(Origin(pool.clone()));
        let (store, _) = pool.open(&directory, FILES, 1, 1).unwrap();
        let mut debt = Debt::default();
        debt.seed = seed;
        Self { pool, store, debt }
    }

    fn commit(&mut self, batch: &Batch, durability: Durability) -> Result<(), Refusal> {
        let result = self.store.commit(batch, durability);
        if result.is_ok() {
            self.debt.charge(self.store.written());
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
        self.debt.pay(self.store.written(), more == Ok(true));
        more
    }
}

/// The default maintenance slice, the most a call writes outside a freeze.
const SLICE: u64 = 32 * 1024;

#[derive(Clone, Copy, Debug)]
enum Shape {
    /// Strict batches of 100 rows.
    Batches,
    /// Strict commits of one row.
    Rows,
    /// Relaxed batches of 100 rows.
    Relaxed,
}

#[derive(Debug, Default)]
struct Fill {
    commits: u64,
    busy: u64,
    /// Commits that ran maintenance in their acknowledgement, under a bound of the logs.
    pressed: u64,
    /// The most maintenance calls and bytes between one write's reply and the next write.
    calls: u64,
    wait: u64,
    /// The most a commit added to the log, and what the fill added and maintenance wrote.
    added: u64,
    log: u64,
    maintained: u64,
    /// The caller's maintenance calls after the last write until nothing is owed.
    settle: u64,
}

fn batch(from: u64, rows: u64) -> Batch {
    let put = |row| Operation::Put(format!("{row:040}").into_bytes(), vec![row as u8; 300]);
    Batch::new((from..from + rows).map(put)).unwrap()
}

/// Fills an empty store to `rows` by commits sent back to back, and checks the wait of
/// each against its charge.
fn fill(shape: Shape, rows: u64, seed: Seed) -> Result<Fill, String> {
    let mut store = Session::open(seed);
    let (size, durability) = match shape {
        Shape::Batches => (100, Durability::Strict),
        Shape::Rows => (1, Durability::Strict),
        Shape::Relaxed => (100, Durability::Relaxed),
    };
    let mut fill = Fill::default();
    for from in (0..rows).step_by(size as usize) {
        let before = store.store.written();
        loop {
            match store.commit(&batch(from, size), durability) {
                Ok(()) => break,
                // A caller that paces maintenance itself: a request, then the commit again.
                Err(Refusal::Busy) => {
                    fill.busy += 1;
                    store.maintain().map_err(|refusal| refusal.to_string())?;
                }
                Err(refusal) => return Err(refusal.to_string()),
            }
        }
        let after = store.store.written();
        let (added, mut calls) = (after.0 - before.0, 0);
        while store.debt.owed() {
            store.maintain().map_err(|refusal| refusal.to_string())?;
            calls += 1;
        }
        let wait = store.store.written().1 - after.1;
        if wait >= CHARGE * added + SLICE || calls > (CHARGE * added).div_ceil(UNIT as u64) {
            return Err(format!(
                "a commit that added {added} bytes was followed by {calls} calls and {wait} bytes"
            ));
        }
        fill.commits += 1;
        fill.calls = fill.calls.max(calls);
        fill.wait = fill.wait.max(wait);
        fill.added = fill.added.max(added);
        fill.pressed = store.store.backpressure_count();
        (fill.log, fill.maintained, _) = store.store.written();
        if [512_000, 1_000_000].contains(&(from + size)) && seed == Seed::Sound {
            println!("{shape:?} at {} rows: {fill:?}", from + size);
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
    let mut held = 0;
    let all = super::ALL;
    store
        .store
        .range(all, &mut |_, _| {
            held += 1;
            true
        })
        .map_err(|refusal| refusal.to_string())?;
    if held != rows {
        return Err(format!("the store holds {held} rows of {rows}"));
    }
    if fill.busy != 0 || fill.pressed != 0 {
        return Err(format!("{fill:?}: a write was refused or ran maintenance"));
    }
    Ok(fill)
}

fn paced(shape: Shape, rows: u64) -> Fill {
    let started = std::time::Instant::now();
    let fill = fill(shape, rows, Seed::Sound).unwrap();
    println!(
        "{shape:?} to {rows} rows: {fill:?} in {:?}",
        started.elapsed()
    );
    fill
}

#[test]
fn writes_sent_back_to_back_are_slowed_and_not_refused() {
    for shape in [Shape::Batches, Shape::Rows, Shape::Relaxed] {
        for rows in [8_000, 64_000] {
            paced(shape, rows);
        }
    }
}

#[test]
#[ignore = "hourly"]
fn hourly_writes_sent_back_to_back_are_slowed_and_not_refused() {
    // Each fill prints its counts at 512,000 and 1,000,000 rows and goes on, so that
    // the merge into the oldest run that begins near 970,000 rows is finished.
    for shape in [Shape::Batches, Shape::Rows, Shape::Relaxed] {
        paced(shape, 1_100_000);
    }
}

#[test]
fn seeded_debt_that_charges_nothing_is_refused() {
    let refused = fill(Shape::Batches, 64_000, Seed::PaysNothing).unwrap_err();
    println!("a debt that charges nothing, its caller retrying: {refused}");
    assert!(refused.contains("a write was refused"), "{refused}");
}

#[test]
fn seeded_debt_that_pays_all_that_is_owed_is_refused() {
    let refused = fill(Shape::Batches, 64_000, Seed::PaysAll).unwrap_err();
    assert!(refused.contains("was followed by"), "{refused}");
}
