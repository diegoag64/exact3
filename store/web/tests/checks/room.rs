//! The store asks the host for its allowance before each freeze and each merge between
//! levels begins, and decides on that figure (LLP 1172.026.004 §5).
use super::levels::scaled;
use super::*;
use exact_store_api::Operation;

const DIR: &str = "";
const ROOMY: u64 = 1 << 40;

fn put(row: u32) -> Operation {
    sized(row, 300)
}

fn sized(row: u32, value: usize) -> Operation {
    let mut key = row.to_be_bytes().to_vec();
    key.resize(40, 7);
    Operation::Put(key, vec![row as u8; value])
}

fn rows(from: u32, count: u32) -> Batch {
    Batch::new((from..from + count).map(put)).unwrap()
}

/// What one history asked of its host.
#[derive(Debug, Default, Eq, PartialEq)]
struct Asked {
    commits: u64,
    freezes: u64,
    merges: u64,
    /// The calls refused for room: a freeze that did not begin, and commits.
    refused: u64,
    /// The allowance calls after the open's.
    asks: u64,
}

/// Fills a store to `rows` in batches of 100 rows of 150 bytes, which the test's disk
/// holds in one file at 64,000 rows, two maintenance calls behind each, under
/// bounds at a thirty-second, so that it freezes and merges between levels. Then the
/// host states no room: commits are accepted on the figure last read until a freeze is
/// owed, that freeze does not begin, and three more commits are refused. Counts the
/// freezes and the merges begun and the allowance calls. The law (W10): a call for each
/// freeze begun, each merge begun and each refusal, and none for a commit the store
/// accepts.
fn fill(rows_held: u32, defect: Defect) -> Result<Asked, String> {
    let driver = {
        let mut driver = directory(TestHost::default(), defect);
        driver.inner.options = scaled();
        driver
    };
    driver.host.allowance.set(Some(ROOMY));
    let disk = driver.prepare(Path::new(DIR));
    let mut store = driver.open(Path::new(DIR), 1).unwrap();
    let opened = driver.host.asks.get();
    let mut asked = Asked::default();
    let rows = |from, count| Batch::new((from..from + count).map(|row| sized(row, 150))).unwrap();
    let mut seen = (store.live(), None);
    let mut note = |store: &WebStore<CountedFiles>, asked: &mut Asked| {
        let now = (store.live(), store.merge.as_ref().map(|merge| merge.file));
        asked.freezes += u64::from(now.0 != seen.0);
        asked.merges += u64::from(now.1.is_some() && now.1 != seen.1);
        seen = now;
    };
    let mut maintain = |store: &mut WebStore<CountedFiles>, asked: &mut Asked| {
        serve(&disk, store, true);
        let more = store.maintain().map_err(|refusal| refusal.to_string())?;
        note(store, asked);
        Ok::<bool, String>(more)
    };
    for from in (0..rows_held).step_by(100) {
        let mode = if from / 100 % 20 == 0 {
            Durability::Strict
        } else {
            Durability::Relaxed
        };
        for sent in 0.. {
            match store.commit(&rows(from, 100), mode) {
                Ok(()) => break,
                Err(Refusal::Busy) if sent < 4_096 => drop(maintain(&mut store, &mut asked)?),
                Err(refusal) => return Err(format!("{from} rows: {refusal}")),
            }
        }
        asked.commits += 1;
        for _ in 0..2 {
            maintain(&mut store, &mut asked)?;
        }
    }
    while maintain(&mut store, &mut asked)? {}
    let law = |asked: &mut Asked| {
        asked.asks = driver.host.asks.get() - opened;
        let law = asked.freezes + asked.merges + asked.refused;
        if asked.asks == law {
            return Ok(());
        }
        Err(format!(
            "{} allowance calls for {} commits, {} freezes, {} merges and {} refusals, where the law is {law}",
            asked.asks, asked.commits, asked.freezes, asked.merges, asked.refused
        ))
    };
    law(&mut asked)?;
    // The fixture must freeze and merge, or the law is counted over nothing.
    let floor = u64::from(rows_held) / 400;
    if asked.freezes < floor || (asked.merges == 0 && rows_held >= 8_000) {
        return Err(format!("{asked:?}: under {floor} freezes or no merge"));
    }
    driver.host.allowance.set(Some(0));
    let mut from = rows_held;
    while !store.freeze_due() {
        let commit = store.commit(&rows(from, 100), Durability::Relaxed);
        commit.map_err(|refusal| format!("on the figure last read: {refusal}"))?;
        (from, asked.commits) = (from + 100, asked.commits + 1);
    }
    serve(&disk, &store, true);
    let refusals = [store.maintain().map(drop)]
        .into_iter()
        .chain((0..3).map(|row| store.commit(&rows(from + row, 1), Durability::Strict)));
    for refusal in refusals {
        if refusal != Err(Refusal::Full) {
            return Err(format!("a host with no room was answered {refusal:?}"));
        }
        asked.refused += 1;
    }
    law(&mut asked)?;
    println!("{rows_held} rows: {asked:?}");
    Ok(asked)
}

#[test]
fn the_allowance_is_asked_once_for_each_freeze_and_merge_begun() {
    for rows in [1_000, 8_000] {
        fill(rows, Defect::None).unwrap();
    }
}

#[test]
#[ignore = "hourly"]
fn hourly_the_allowance_is_asked_once_for_each_freeze_and_merge_begun() {
    for rows in [1_000, 64_000] {
        fill(rows, Defect::None).unwrap();
    }
}

#[test]
fn seeded_stores_that_ask_at_every_commit_or_only_at_a_refusal_are_refused() {
    for defect in [Defect::AsksEachCommit, Defect::BeginsUnasked] {
        for rows in [1_000, 8_000] {
            let refused = fill(rows, defect).unwrap_err();
            println!("{rows} rows: {refused}");
            assert!(refused.contains("where the law is"), "{refused}");
        }
    }
}

/// A store with a freeze owed, and its rows.
struct Owed {
    driver: Driver,
    disk: Files,
    store: WebStore<CountedFiles>,
    held: u32,
}

impl Owed {
    /// Twenty strict rows under a freeze owed at 4 KiB of records. With `bound`, an open
    /// may replay 8 KiB, so the next batch of ten rows runs its freeze inside the commit.
    fn new(defect: Defect, bound: bool) -> Self {
        let mut driver = directory(TestHost::default(), defect);
        driver.inner.options.freeze_bytes = 4_096;
        if bound {
            driver.inner.options.replay_bytes = 8_192;
        }
        driver.host.allowance.set(Some(ROOMY));
        let disk = driver.prepare(Path::new(DIR));
        let mut store = driver.open(Path::new(DIR), 1).unwrap();
        for from in (0..20).step_by(10) {
            store.commit(&rows(from, 10), Durability::Strict).unwrap();
        }
        serve(&disk, &store, true);
        assert!(store.freeze_due() && store.state.frozen.is_none());
        Self {
            driver,
            disk,
            store,
            held: 20,
        }
    }

    /// The host's figure, and whether its disk is as full as that figure says.
    fn host(&self, allowance: u64) {
        self.driver.host.allowance.set(Some(allowance));
        self.driver.host.fill.always.set(allowance != ROOMY);
    }

    fn reads(&self) -> bool {
        reads(&self.store, self.held)
    }

    /// The call under a host whose figure fell: `expected`, with no file changed, the
    /// handle not stopped and every acknowledged row read.
    fn refused(
        &mut self,
        call: impl FnOnce(&mut WebStore<CountedFiles>) -> Result<(), Refusal>,
        expected: Refusal,
    ) -> Result<(), String> {
        let before = (self.disk.crash(), self.driver.host.fill.mutations.get());
        let answer = call(&mut self.store);
        let changed = (self.disk.crash(), self.driver.host.fill.mutations.get()) != before;
        let stopped = self.store.stopped.clone();
        if answer != Err(expected) || changed || stopped.is_some() || !self.reads() {
            return Err(format!(
                "under a fallen allowance the call answered {answer:?}, {} a file, and left the handle {}",
                if changed { "changed" } else { "changed no" },
                stopped.map_or("answering".into(), |refusal| format!("stopped: {refusal}")),
            ));
        }
        Ok(())
    }
}

/// Every row acknowledged, by a range and by a point read of the last.
fn reads(store: &WebStore<CountedFiles>, held: u32) -> bool {
    let mut count = 0;
    let all = store.range(ALL, &mut |_, _| {
        count += 1;
        true
    });
    let Operation::Put(key, value) = put(held - 1) else {
        unreachable!()
    };
    all.is_ok() && count == held && store.get(&key) == Ok(Some(value))
}

fn maintained(store: &mut WebStore<CountedFiles>) -> Result<(), Refusal> {
    store.maintain().map(drop)
}

/// The host's figure falls, between two commits, under what the next freeze needs, and
/// its disk is full. The freeze does not begin, by a maintenance call or (`bound`) inside
/// a commit at a bound of the logs; a put is answered busy where the figure holds it
/// alone and full where it does not; and with the figure back the next call freezes.
fn falls(defect: Defect, bound: bool) -> Result<(), String> {
    let mut owed = Owed::new(defect, bound);
    let now = owed.store.charge(owed.store.log.end, 0, 0, false)[0];
    let next = rows(owed.held, 10);
    let commit = |store: &mut WebStore<CountedFiles>| store.commit(&next, Durability::Strict);
    owed.host(now - 1);
    if bound {
        owed.refused(commit, Refusal::Full)?;
    }
    owed.refused(maintained, Refusal::Full)?;
    if !bound {
        // Maintenance has a record to clear and the figure holds the batch alone.
        owed.refused(commit, Refusal::Busy)?;
    }
    owed.host(0);
    owed.refused(maintained, Refusal::Full)?;
    owed.refused(commit, Refusal::Full)?;
    owed.host(ROOMY);
    let call = if bound {
        commit(&mut owed.store).or_else(|refusal| match refusal {
            // The freeze is the commit's one slice, and the flush behind it makes its room.
            Refusal::Busy => Ok(()),
            refusal => Err(refusal),
        })
    } else {
        maintained(&mut owed.store)
    };
    if call != Ok(()) || owed.store.state.frozen.is_none() {
        return Err(format!(
            "with the allowance back the next call answered {call:?} and froze nothing"
        ));
    }
    for _ in 0..64 {
        serve(&owed.disk, &owed.store, true);
        if owed.store.maintain() == Ok(false) {
            break;
        }
    }
    let committed = owed.store.commit(&rows(owed.held, 10), Durability::Strict);
    owed.held += 10;
    if committed != Ok(()) || !owed.reads() {
        return Err(format!("the store did not go on: {committed:?}"));
    }
    let Owed {
        driver,
        store,
        held,
        ..
    } = owed;
    drop(store);
    if !reads(&driver.open(Path::new(DIR), 1).unwrap(), held) {
        return Err("the next open lost a row".into());
    }
    Ok(())
}

#[test]
fn a_freeze_does_not_begin_under_an_allowance_that_fell() {
    for bound in [false, true] {
        falls(Defect::None, bound).unwrap();
    }
}

#[test]
fn seeded_store_that_begins_a_freeze_unasked_is_refused() {
    for bound in [false, true] {
        let refused = falls(Defect::BeginsUnasked, bound).unwrap_err();
        println!("a freeze begun on the figure last read (in a commit: {bound}): {refused}");
        assert!(
            refused.contains("changed a file") && refused.contains("stopped"),
            "{refused}"
        );
    }
}

/// The reverse: a higher allowance is seen at the next freeze, with no refusal between.
fn rises(defect: Defect) -> Result<(), String> {
    let mut owed = Owed::new(defect, false);
    let read = |owed: &Owed| owed.store.space().unwrap().allowance;
    owed.driver.host.allowance.set(Some(2 * ROOMY));
    if read(&owed) != Some(ROOMY) {
        return Err("the store asked before its freeze".into());
    }
    if owed.store.maintain() != Ok(true) || owed.store.state.frozen.is_none() {
        return Err("the freeze was not taken".into());
    }
    match read(&owed) {
        Some(figure) if figure == 2 * ROOMY => Ok(()),
        figure => Err(format!(
            "after the freeze the store holds {figure:?}, where the host states more"
        )),
    }
}

#[test]
fn a_higher_allowance_is_seen_at_the_next_freeze() {
    rises(Defect::None).unwrap();
    let refused = rises(Defect::BeginsUnasked).unwrap_err();
    println!("a store that asks only at a refusal: {refused}");
    assert!(refused.contains("where the host states more"), "{refused}");
}
