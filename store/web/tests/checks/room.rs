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
    /// The commits the figure last read did not hold and the figure then read admitted.
    reread: u64,
    /// The allowance calls after the open's.
    asks: u64,
}

/// Fills a store to `rows` in batches of 100 rows of 150 bytes, which the test's disk
/// holds in one file at 64,000 rows, two maintenance calls behind each, under
/// bounds at a thirty-second, so that it freezes and merges between levels. Then the
/// host states no room: commits are accepted on the figure last read until a freeze is
/// owed, that freeze does not begin, and three more commits are refused. Counts the
/// freezes and the merges begun and the allowance calls. The law (W10): a call for each
/// freeze begun, each merge begun, each refusal and each commit the figure last read did
/// not hold, and none for a commit that figure holds. Where the figure `rises`, the host
/// states only what the store holds before one freeze in four, which reads that, and
/// its room again behind it, so the next commit is admitted on a second reading.
fn fill(rows_held: u32, defect: Defect, rises: bool) -> Result<Asked, String> {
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
    let (falls, mut due) = (Cell::new(rises), 0);
    let mut maintain = |store: &mut WebStore<CountedFiles>, asked: &mut Asked| {
        serve(&disk, store, true);
        // A call in which a freeze may begin: none is under way and nothing is handed back.
        let idle = store.rewrite.is_none() && store.retired.is_none();
        let freeze = idle && store.freeze_due() && store.state.frozen.is_none();
        due += u32::from(falls.get() && freeze);
        if falls.get() && freeze && due % 4 == 2 {
            let holds = store.charge(store.log.end, 0, 0, false)[0];
            driver.host.allowance.set(Some(holds));
        }
        let more = store.maintain().map_err(|refusal| refusal.to_string())?;
        driver.host.allowance.set(Some(ROOMY));
        note(store, asked);
        Ok::<bool, String>(more)
    };
    let figure = |store: &WebStore<CountedFiles>| store.space().unwrap().allowance;
    let begun = |store: &WebStore<CountedFiles>| (store.live(), store.merge.is_some());
    for from in (0..rows_held).step_by(100) {
        let mode = if from / 100 % 20 == 0 {
            Durability::Strict
        } else {
            Durability::Relaxed
        };
        // The last commits read the host's room again, for the second part.
        falls.set(rises && from + 400 < rows_held);
        for sent in 0.. {
            let (read, jobs) = (figure(&store), begun(&store));
            match store.commit(&rows(from, 100), mode) {
                Ok(()) => {
                    let reread = figure(&store) != read && begun(&store) == jobs;
                    asked.reread += u64::from(reread);
                    break;
                }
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
        let law = asked.freezes + asked.merges + asked.refused + asked.reread;
        if asked.asks == law {
            return Ok(());
        }
        Err(format!(
            "{} allowance calls for {} commits, {} freezes, {} merges, {} refusals and {} commits admitted on a second reading, where the law is {law}",
            asked.asks, asked.commits, asked.freezes, asked.merges, asked.refused, asked.reread
        ))
    };
    law(&mut asked)?;
    if rises && asked.reread < u64::from(rows_held) / 4_000 + 1 {
        return Err(format!(
            "{asked:?}: too few commits were admitted on a second reading"
        ));
    }
    // The fixture must freeze and merge, or the law is counted over nothing. Under a
    // figure that rises one freeze in four takes every run, and no merge need fall due.
    let floor = u64::from(rows_held) / 400;
    if asked.freezes < floor || (asked.merges == 0 && rows_held >= 8_000 && !rises) {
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
        fill(rows, Defect::None, false).unwrap();
        fill(rows, Defect::None, true).unwrap();
    }
}

#[test]
#[ignore = "hourly"]
fn hourly_the_allowance_is_asked_once_for_each_freeze_and_merge_begun() {
    for rows in [1_000, 64_000] {
        fill(rows, Defect::None, false).unwrap();
        fill(rows, Defect::None, true).unwrap();
    }
}

fn seeded_asks(rows: u32) {
    for defect in [Defect::AsksEachCommit, Defect::BeginsUnasked] {
        let refused = fill(rows, defect, false).unwrap_err();
        println!("{rows} rows: {refused}");
        assert!(refused.contains("where the law is"), "{refused}");
    }
    let refused = fill(rows, Defect::AsksEachCommit, true).unwrap_err();
    println!("{rows} rows under a figure that rises: {refused}");
    assert!(refused.contains("where the law is"), "{refused}");
}

#[test]
fn seeded_stores_that_ask_at_every_commit_or_only_at_a_refusal_are_refused() {
    seeded_asks(1_000);
}

#[test]
#[ignore = "hourly: the seeded stores that ask at every commit or only at a refusal, at 8,000 rows"]
fn hourly_seeded_stores_that_ask_at_every_commit_or_only_at_a_refusal_are_refused() {
    seeded_asks(8_000);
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
        Self::under(defect, bound, Some(ROOMY))
    }

    /// The same store, opened under a host that states `figure`.
    fn under(defect: Defect, bound: bool, figure: Option<u64>) -> Self {
        Self::sized(defect, bound, figure, 1)
    }

    /// The same store with `scale` times the rows under `scale` times the bounds.
    fn sized(defect: Defect, bound: bool, figure: Option<u64>, scale: u32) -> Self {
        let mut driver = directory(TestHost::default(), defect);
        driver.inner.options.freeze_bytes = 4_096 * u64::from(scale);
        if bound {
            driver.inner.options.replay_bytes = 8_192 * u64::from(scale);
        }
        driver.host.allowance.set(figure);
        let disk = driver.prepare(Path::new(DIR));
        let mut store = driver.open(Path::new(DIR), 1).unwrap();
        for from in (0..20 * scale).step_by(10) {
            store.commit(&rows(from, 10), Durability::Strict).unwrap();
        }
        serve(&disk, &store, true);
        assert!(store.freeze_due() && store.state.frozen.is_none());
        Self {
            driver,
            disk,
            store,
            held: 20 * scale,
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

/// A list of six runs, none of the newest level, so that a freeze has no place in it,
/// with a merge between levels due on the figure last read, a freeze owed and no job in
/// flight.
fn full_list(defect: Defect) -> Owed {
    let mut driver = directory(TestHost::default(), defect);
    driver.inner.options.freeze_bytes = 4_096;
    driver.inner.options.level_bytes = 1;
    driver.host.allowance.set(Some(ROOMY));
    let disk = driver.prepare(Path::new(DIR));
    let mut store = driver.open(Path::new(DIR), 1).unwrap();
    for run in 0..6 {
        store
            .commit(&rows(run * 10, 10), Durability::Strict)
            .unwrap();
        assert!(store.choose_job(Chosen::Flush(0)));
        while {
            serve(&disk, &store, true);
            store.maintain().unwrap()
        } {}
    }
    // The list is the policy's again: six runs of one level owe a merge.
    store.chosen = false;
    for from in [60, 70] {
        store.commit(&rows(from, 10), Durability::Strict).unwrap();
    }
    serve(&disk, &store, true);
    let jobs = store.rewrite.is_none() && store.merge.is_none() && store.retired.is_none();
    assert!(store.runs.len() == 6 && jobs && store.freeze_due() && store.owes_work());
    assert!(store.place().is_none() && store.merge_job().is_some());
    Owed {
        driver,
        disk,
        store,
        held: 80,
    }
}

/// The host's figure falls under what the merge needs while a freeze is owed over a full
/// list. The call asks once and decides on that figure: the merge does not begin, so the
/// list is not waiting for one, and the freeze is taken where the figure holds the store
/// (`holds`) and answered full where it does not. A call that answered idle there would
/// leave the freeze owed and tell a host that paces maintenance that nothing is.
fn falls_under_a_merge(defect: Defect, holds: bool) -> Result<(), String> {
    let mut owed = full_list(defect);
    let now = owed.store.charge(owed.store.log.end, 0, 0, false)[0];
    owed.driver
        .host
        .allowance
        .set(Some(if holds { now } else { 0 }));
    let asks = owed.driver.host.asks.get();
    let answer = owed.store.maintain();
    let asked = owed.driver.host.asks.get() - asks;
    let frozen = owed.store.state.frozen.is_some();
    let wanted = if holds { Ok(true) } else { Err(Refusal::Full) };
    if answer != wanted || frozen != holds || asked != 1 || owed.store.merge.is_some() {
        return Err(format!(
            "over a full list the call answered {answer:?} after {asked} allowance calls, with the freeze {} and still owed: {}",
            if frozen { "taken" } else { "not taken" },
            owed.store.freeze_due(),
        ));
    }
    if !owed.reads() || owed.store.stopped.is_some() {
        return Err("the handle lost a row or stopped".into());
    }
    Ok(())
}

#[test]
fn a_freeze_owed_over_a_full_list_is_not_hidden_by_a_merge_the_allowance_no_longer_holds() {
    for holds in [true, false] {
        falls_under_a_merge(Defect::None, holds).unwrap();
    }
}

#[test]
fn seeded_store_that_routes_on_the_figure_last_read_is_refused() {
    for holds in [true, false] {
        let refused = falls_under_a_merge(Defect::RoutesOnStaleFigure, holds).unwrap_err();
        println!("a full list routed on the figure last read (the figure holds the store: {holds}): {refused}");
        assert!(
            refused.contains("answered Ok(false)") && refused.contains("still owed: true"),
            "{refused}"
        );
    }
}

/// A host that states no allowance at the open and a figure later is asked again before
/// the next freeze, and the freeze is held to that figure: full with no file changed
/// under one that does not hold the store, and taken once it does. Then the figure goes
/// absent, which is no bound, and comes back, and each is seen at the next freeze.
fn stated_later(defect: Defect) -> Result<(), String> {
    let mut owed = Owed::under(defect, false, None);
    if owed.store.space().unwrap().allowance.is_some() {
        return Err("a figure where the host stated none".into());
    }
    let now = owed.store.charge(owed.store.log.end, 0, 0, false)[0];
    owed.host(now - 1);
    owed.refused(maintained, Refusal::Full)?;
    let next = rows(owed.held, 10);
    owed.refused(
        |store| store.commit(&next, Durability::Strict),
        Refusal::Busy,
    )?;
    owed.host(ROOMY);
    let mut freezes = |owed: &mut Owed, wanted: Option<u64>| {
        let froze = owed.store.maintain() == Ok(true) && owed.store.state.frozen.is_some();
        let figure = owed.store.space().unwrap().allowance;
        if !froze || figure != wanted {
            return Err(format!(
                "a freeze under a host that states {wanted:?} was taken: {froze}, on the figure {figure:?}"
            ));
        }
        for _ in 0..64 {
            serve(&owed.disk, &owed.store, true);
            if owed.store.maintain() == Ok(false) {
                break;
            }
        }
        let batch = rows(owed.held, 20);
        let committed = owed.store.commit(&batch, Durability::Strict);
        owed.held += 20;
        if committed != Ok(()) || !owed.store.freeze_due() || !owed.reads() {
            return Err(format!("the store did not go on: {committed:?}"));
        }
        Ok(())
    };
    freezes(&mut owed, Some(ROOMY))?;
    owed.driver.host.allowance.set(None);
    freezes(&mut owed, None)?;
    let now = owed.store.charge(owed.store.log.end, 0, 0, false)[0];
    owed.host(now - 1);
    owed.refused(maintained, Refusal::Full)?;
    owed.host(ROOMY);
    freezes(&mut owed, Some(ROOMY))
}

#[test]
fn an_allowance_absent_at_the_open_is_asked_again_and_a_freeze_is_held_to_it() {
    stated_later(Defect::None).unwrap();
}

#[test]
fn seeded_store_that_never_asks_a_host_that_stated_no_allowance_is_refused() {
    let refused = stated_later(Defect::AbsentNeverAsked).unwrap_err();
    println!("a host that stated no allowance at the open, never asked again: {refused}");
    assert!(
        refused.contains("changed a file") && refused.contains("stopped"),
        "{refused}"
    );
}

/// The files handed back before the first figure are counted from that figure: a freeze
/// the figure holds only once the host has removed them waits for that, and is taken
/// when it has.
fn counts_what_was_handed_back(defect: Defect) -> Result<(), String> {
    let mut owed = Owed::under(defect, false, None);
    // A freeze and its flush with no file removed: the old log is the host's to remove.
    for _ in 0..64 {
        serve(&owed.disk, &owed.store, false);
        if owed.store.maintain() == Ok(false) {
            break;
        }
    }
    let batch = rows(owed.held, 20);
    owed.store.commit(&batch, Durability::Strict).unwrap();
    owed.held += 20;
    serve(&owed.disk, &owed.store, false);
    let debris: u64 = (owed.store.finished().iter())
        .filter_map(|file| owed.disk.len(*file).ok())
        .sum();
    assert!(debris > 0 && owed.store.freeze_due() && owed.store.state.frozen.is_none());
    let now = owed.store.charge(owed.store.log.end, 0, 0, false)[0];
    owed.driver.host.allowance.set(Some(now + debris - 1));
    let waits = owed.store.maintain();
    if waits != Ok(true) || owed.store.state.frozen.is_some() {
        return Err(format!(
            "a freeze the figure does not hold beside {debris} bytes handed back answered {waits:?} and was taken: {}",
            owed.store.state.frozen.is_some()
        ));
    }
    serve(&owed.disk, &owed.store, true);
    if owed.store.maintain() != Ok(true) || owed.store.state.frozen.is_none() || !owed.reads() {
        return Err("with the files removed the freeze was not taken".into());
    }
    Ok(())
}

#[test]
fn files_handed_back_before_the_first_figure_are_counted_from_it() {
    counts_what_was_handed_back(Defect::None).unwrap();
    for seed in [Defect::AbsentNeverAsked, Defect::LateFigureUncounted] {
        let refused = counts_what_was_handed_back(seed).unwrap_err();
        println!("files handed back before the first figure: {refused}");
        assert!(refused.contains("was taken: true"), "{refused}");
    }
}

/// A commit the figure last read does not hold is asked for once, though its own slice
/// begins a freeze and it reserves again behind that (LLP 1172.026.004 §5). The figure
/// last read holds the store and not the commit. The host then states what the commit
/// needs before its freeze, which is less than it needs behind it: the first reserve
/// asks and is admitted, the slice asks for the freeze it begins, and the second reserve
/// is refused on a figure this call has read. The law counts two asks: one for the
/// commit and one for the freeze, at 20 rows held as at 160, and where a commit may run
/// one slice as where it may run eight.
fn asked_in_a_commit_that_freezes(defect: Defect, scale: u32) -> Result<(), String> {
    let mut owed = Owed::sized(defect, true, Some(ROOMY), scale);
    owed.store.commit_slice_limit = scale as usize;
    let next = rows(owed.held, 10 * scale);
    let standing = owed.store.charge(owed.store.log.end, 0, 0, false)[0];
    let reserved = owed.store.reservation(&next, Durability::Strict).unwrap();
    let end = reserved.end(owed.store.log.end).unwrap();
    let [now, later] = (owed.store).charge(end, reserved.puts, reserved.max_key, true);
    owed.host(standing - 1);
    owed.refused(maintained, Refusal::Full)?;
    // The host's disk has room: only its figure is low.
    owed.driver.host.fill.always.set(false);
    owed.driver.host.allowance.set(Some(now.max(later)));
    let asks = owed.driver.host.asks.get();
    let answer = owed.store.commit(&next, Durability::Strict);
    let asks = owed.driver.host.asks.get() - asks;
    // The fixture must be that history, or the law is counted over nothing.
    if answer != Err(Refusal::Busy) || owed.store.state.frozen.is_none() {
        return Err(format!(
            "the commit answered {answer:?} and its slice began a freeze: {}",
            owed.store.state.frozen.is_some()
        ));
    }
    if asks != 2 {
        return Err(format!(
            "{asks} allowance calls for one commit the figure last read did not hold and the one freeze its slice began, where the law is 2"
        ));
    }
    // The refused commit left no row, and with room the store goes on.
    owed.host(ROOMY);
    for _ in 0..64 {
        serve(&owed.disk, &owed.store, true);
        if owed.store.maintain() == Ok(false) {
            break;
        }
    }
    let committed = owed.store.commit(&next, Durability::Strict);
    let before = owed.reads();
    owed.held += 10 * scale;
    if committed != Ok(()) || before || !owed.reads() {
        return Err(format!("the store did not go on: {committed:?}"));
    }
    Ok(())
}

#[test]
fn a_commit_whose_slice_begins_a_freeze_is_asked_for_once() {
    for scale in [1, 8] {
        asked_in_a_commit_that_freezes(Defect::None, scale).unwrap();
    }
}

/// A host that states no figure until a commit's own slice begins a freeze: the freeze
/// reads the figure, which holds the store and the freeze and not the batch, and the
/// batch behind that slice is held to it (LLP 1172.026.004 §5). The commit is answered
/// busy with the store within the figure, and with room it is taken.
fn first_figure_read_inside_a_commit(defect: Defect) -> Result<(), String> {
    let mut owed = Owed::sized(defect, true, None, 1);
    // A commit may run its freeze to the end, so that only the figure refuses the batch.
    owed.store.commit_slice_limit = 64;
    let next = rows(owed.held, 10);
    let figure = owed.store.charge(owed.store.log.end, 0, 0, false)[0];
    owed.driver.host.allowance.set(Some(figure));
    let live = owed.store.live();
    let answer = owed.store.commit(&next, Durability::Strict);
    let (read, froze) = (
        owed.store.space().unwrap().allowance,
        owed.store.live() != live,
    );
    // The fixture must be that history: the slice began the freeze on the figure it read.
    if read != Some(figure) || !froze {
        return Err(format!("the slice began a freeze: {froze}, on {read:?}"));
    }
    let now = owed.store.charge(owed.store.log.end, 0, 0, false)[0];
    if answer != Err(Refusal::Busy) || now > figure || !owed.reads() {
        return Err(format!(
            "a batch behind the freeze that read the first figure, {figure} B, answered {answer:?} and left the store at {now} B"
        ));
    }
    owed.host(ROOMY);
    for _ in 0..64 {
        serve(&owed.disk, &owed.store, true);
        if owed.store.maintain() == Ok(false) {
            break;
        }
    }
    let committed = owed.store.commit(&next, Durability::Strict);
    owed.held += 10;
    if committed != Ok(()) || !owed.reads() {
        return Err(format!("the store did not go on: {committed:?}"));
    }
    Ok(())
}

#[test]
fn a_batch_behind_the_freeze_that_reads_the_first_figure_is_held_to_it() {
    first_figure_read_inside_a_commit(Defect::None).unwrap();
    let refused = first_figure_read_inside_a_commit(Defect::BatchUnheld).unwrap_err();
    println!("a commit that began with no figure, never held to one: {refused}");
    assert!(refused.contains("answered Ok(())"), "{refused}");
}

#[test]
fn seeded_store_that_asks_at_each_reserve_of_a_commit_is_refused() {
    for scale in [1, 8] {
        let refused = asked_in_a_commit_that_freezes(Defect::AsksEachReserve, scale).unwrap_err();
        println!(
            "a commit that asks at each reserve, at {} rows held: {refused}",
            20 * scale
        );
        assert!(refused.starts_with("3 allowance calls"), "{refused}");
    }
}

const UNOWED: &str = "a commit refused for room left no work owed";
const UNBEGUN: &str = "the call after a commit refused for room began no freeze";

/// A commit refused for room leaves work owed, and the next call begins it (LLP
/// 1172.026.004 §5). No bound of the logs owes a freeze here and the host states 1 MiB:
/// batches of 100 rows are admitted with nothing owed until one is answered busy for
/// room. The store's pace then says work is owed, which is what a host's debt reads,
/// and one maintenance call freezes the log and begins the flush of every run.
fn refused_for_room(defect: Defect) -> Result<u32, &'static str> {
    let mut driver = directory(TestHost::default(), defect);
    driver.inner.options = never_frozen();
    driver.host.allowance.set(Some(1 << 20));
    let disk = driver.prepare(Path::new(DIR));
    let mut store = driver.open(Path::new(DIR), 1).unwrap();
    let mut admitted = 0;
    let refusal = loop {
        assert!(!store.written().owes && store.rewrite.is_none());
        match store.commit(&rows(100 * admitted, 100), Durability::Strict) {
            Ok(()) => admitted += 1,
            Err(refusal) => break refusal,
        }
    };
    assert!(
        admitted >= 4 && refusal == Refusal::Busy,
        "{admitted} commits, then {refusal}"
    );
    if !store.written().owes {
        return Err(UNOWED);
    }
    serve(&disk, &mut store, true);
    assert_eq!(store.maintain(), Ok(true));
    if store.state.frozen.is_none() || store.rewrite.is_none() {
        return Err(UNBEGUN);
    }
    Ok(admitted)
}

#[test]
fn a_commit_refused_for_room_leaves_work_owed_and_the_next_call_begins_it() {
    refused_for_room(Defect::None).unwrap();
}

/// A store that forgets the refusal says nothing is owed, so no host would call it.
#[test]
fn seeded_commit_refused_for_room_that_owes_nothing_is_refused() {
    assert_eq!(refused_for_room(Defect::NoPressure), Err(UNOWED));
}

/// The job a call began: whether it froze the live log, the runs it took and the runs
/// then listed.
type Began = (bool, std::ops::Range<usize>, usize);

fn began(store: &WebStore<CountedFiles>) -> Option<Began> {
    let job = store.rewrite.as_ref().or(store.merge.as_ref())?.job;
    Some((job.frozen, job.from..job.to, store.runs.len()))
}

const FEWER: &str = "the job behind a commit refused for room took fewer runs than every run";

/// A store of the runs `flushed`, each a batch flushed by itself, opened again under a
/// figure that holds it as it stands and `spare` bytes: the driver, its disk, the handle
/// and the rows it holds.
fn opened_under(
    options: Options,
    flushed: &[Batch],
    live: Option<Batch>,
    spare: impl Fn(&WebStore<CountedFiles>) -> u64,
    defect: Defect,
) -> (Driver, Files, WebStore<CountedFiles>) {
    let mut driver = directory(TestHost::default(), defect);
    driver.inner.options = options;
    driver.host.allowance.set(Some(ROOMY));
    let disk = driver.prepare(Path::new(DIR));
    let mut store = driver.open(Path::new(DIR), 1).unwrap();
    for batch in flushed {
        store.commit(batch, Durability::Strict).unwrap();
        assert!(store.choose_job(Chosen::Flush(0)));
        while {
            serve(&disk, &store, true);
            store.maintain().unwrap()
        } {}
    }
    serve(&disk, &store, true);
    if let Some(batch) = live {
        store.commit(&batch, Durability::Strict).unwrap();
    }
    let figure = store.charge(store.log.end, 0, 0, false)[0] + spare(&store);
    drop(store);
    driver.host.allowance.set(Some(figure));
    let store = driver.open(Path::new(DIR), 1).unwrap();
    assert_eq!(store.space().unwrap().allowance, Some(figure));
    (driver, disk, store)
}

/// The most bytes the output of the first `runs` runs takes.
fn join_bound(store: &WebStore<CountedFiles>, runs: usize) -> u64 {
    let data = store.runs[..runs].iter().map(|run| run.data_bytes()).sum();
    crate::space::run_bound(data, 40)
}

fn deletes(from: u32, count: u32) -> Batch {
    let key = |row| match put(row) {
        Operation::Put(key, _) => Operation::Delete(key),
        delete => delete,
    };
    Batch::new((from..from + count).map(key)).unwrap()
}

/// Maintenance to its rest: the first job a call began, and the bytes the calls wrote.
fn rest(disk: &Files, store: &mut WebStore<CountedFiles>) -> (Option<Began>, u64) {
    let (mut first, before) = (None, store.written().maintained);
    for _ in 0..4_096 {
        serve(disk, store, true);
        let more = store.maintain().unwrap();
        first = first.or_else(|| began(store));
        if !more {
            break;
        }
    }
    serve(disk, store, true);
    (first, store.written().maintained - before)
}

/// A commit refused for room where the live log holds no record: two runs at rest, the
/// newer deleting most of the older, under a figure that holds the store and no more.
/// A put is answered busy, work is owed, and the next call begins the merge of every
/// run with no freeze. Its output drops the dead rows and the put is taken.
fn refused_at_rest(defect: Defect) -> Result<Began, &'static str> {
    let flushed = [rows(0, 100), deletes(0, 80)];
    let (_driver, disk, mut store) =
        opened_under(Options::default(), &flushed, None, |_| 0, defect);
    assert!(store.runs.len() == 2 && !store.owes_work() && store.log.end == format::UNIT);
    let live = store.live();
    let next = rows(100, 10);
    assert_eq!(store.commit(&next, Durability::Strict), Err(Refusal::Busy));
    if !store.written().owes {
        return Err(UNOWED);
    }
    let (first, _) = rest(&disk, &mut store);
    let first = first.ok_or(UNBEGUN)?;
    if first.1 != (0..first.2) {
        return Err(FEWER);
    }
    assert!(store.live() == live && store.runs.len() == 1 && !store.owes_work());
    assert_eq!(store.commit(&next, Durability::Strict), Ok(()));
    let mut held = 0;
    let all = store.range(ALL, &mut |_, _| {
        held += 1;
        true
    });
    assert_eq!((all, held), (Ok(()), 30));
    Ok(first)
}

/// A commit refused for room over a full list that gives a freeze no place, with a
/// merge between levels due that the figure holds and records in the live log. The next
/// call begins the merge of every run and leaves the memtable live; the flush of the
/// live log follows it and takes its output. Returns the two jobs.
fn refused_over_a_full_list(defect: Defect) -> Result<[Began; 2], &'static str> {
    let options = Options {
        freeze_bytes: 4_096,
        level_bytes: 1,
        ..Options::default()
    };
    let flushed: Vec<Batch> = (0..6).map(|run| rows(run * 10, 10)).collect();
    let spare = |store: &WebStore<CountedFiles>| join_bound(store, 2);
    let (_driver, disk, mut store) =
        opened_under(options, &flushed, Some(rows(60, 20)), spare, defect);
    assert!(store.runs.len() == 6 && store.place().is_none() && store.merge_job().is_some());
    let live = store.live();
    let next = rows(80, 40);
    assert_eq!(store.commit(&next, Durability::Strict), Err(Refusal::Busy));
    if !store.written().owes {
        return Err(UNOWED);
    }
    serve(&disk, &store, true);
    assert_eq!(store.maintain(), Ok(true));
    let first = began(&store).ok_or(UNBEGUN)?;
    if first.1 != (0..first.2) {
        return Err(FEWER);
    }
    assert!(store.live() == live && store.state.frozen.is_none());
    while store.merge.is_some() {
        serve(&disk, &store, true);
        assert_eq!(store.maintain(), Ok(true));
    }
    let (second, _) = rest(&disk, &mut store);
    let second = second.ok_or(UNBEGUN)?;
    assert!(reads(&store, 80) && !store.owes_work() && store.stopped.is_none());
    Ok([first, second])
}

/// A commit refused for room over two runs and a live log that holds records, where a
/// freeze has a place in the list: the next call freezes, and its flush takes every run.
fn refused_over_a_live_log(defect: Defect) -> Result<Began, &'static str> {
    let flushed = [rows(0, 50), rows(50, 50)];
    let live = Some(rows(100, 20));
    let (_driver, disk, mut store) =
        opened_under(Options::default(), &flushed, live, |_| 12_000, defect);
    assert!(store.runs.len() == 2 && !store.owes_work() && store.place() == Some(0));
    // The figure holds a run of the live log beside the store, and not this batch.
    let next = rows(120, 60);
    assert_eq!(store.commit(&next, Durability::Strict), Err(Refusal::Busy));
    let (first, _) = rest(&disk, &mut store);
    let first = first.ok_or(UNBEGUN)?;
    if first.1 != (0..first.2) {
        return Err(FEWER);
    }
    assert!(reads(&store, 120) && store.runs.len() == 1 && !store.owes_work());
    Ok(first)
}

/// Four runs of the newest level, the two newest of 10 rows over two of 200, under a
/// figure that holds the store and the join of the two newest and not of three. The
/// join of the four is due and the figure does not hold it, so it is not begun and not
/// owed, and no join of fewer is taken in its place: the list rests at four with
/// nothing owed, no call is refused and every row is read. The commit the figure then
/// refuses for room owes the merge of every run, which leaves one.
fn rests_unjoined(defect: Defect) -> Result<Began, &'static str> {
    let flushed = [rows(0, 200), rows(200, 200), rows(400, 10), rows(410, 10)];
    let spare = |store: &WebStore<CountedFiles>| join_bound(store, 2);
    let (_driver, disk, mut store) =
        opened_under(Options::default(), &flushed, None, spare, defect);
    let newest = store.runs.iter().all(|run| store.level(run) == 0);
    assert!(newest && store.runs.len() == 4);
    assert!(store.holds(join_bound(&store, 2)) && !store.holds(join_bound(&store, 3)));
    serve(&disk, &store, true);
    let idle = store.merge_job().is_none() && store.maintain() == Ok(false);
    assert!(idle && !store.owes_work() && store.runs.len() == 4 && reads(&store, 420));
    let next = rows(420, 40);
    assert_eq!(store.commit(&next, Durability::Strict), Err(Refusal::Busy));
    let (first, wrote) = rest(&disk, &mut store);
    let first = first.ok_or(UNBEGUN)?;
    println!(
        "four runs at rest under a figure that holds a join of two: {first:?} wrote {wrote} B"
    );
    assert!(reads(&store, 420) && store.runs.len() == 1 && !store.owes_work());
    Ok(first)
}

/// The job of every run, by where the refused commit finds the store: the flush of the
/// frozen memtable with every run where the live log holds a record and its freeze has
/// a place; the merge of every run, with no freeze, where the live log holds none; and
/// over a full list with no place and a merge due, that merge of every run and then the
/// flush with its output.
#[test]
fn the_job_behind_a_commit_refused_for_room_takes_every_run() {
    assert_eq!(refused_at_rest(Defect::None), Ok((false, 0..2, 2)));
    assert_eq!(refused_over_a_live_log(Defect::None), Ok((true, 0..2, 2)));
    let [merge, flush] = refused_over_a_full_list(Defect::None).unwrap();
    assert_eq!((merge, flush), ((false, 0..6, 6), (true, 0..1, 1)));
}

/// A store whose next job is the policy's own merges nothing at rest, and over the full
/// list begins the merge of two runs that was due.
#[test]
fn seeded_job_of_fewer_runs_behind_a_refused_commit_is_refused() {
    assert_eq!(refused_at_rest(Defect::RefusedTakesFewer), Err(UNBEGUN));
    let live = refused_over_a_live_log(Defect::RefusedTakesFewer);
    assert_eq!(live, Err(FEWER));
    assert_eq!(rests_unjoined(Defect::RefusedTakesFewer), Err(UNBEGUN));
    let fewer = refused_over_a_full_list(Defect::RefusedTakesFewer);
    assert_eq!(fewer.map(drop), Err(FEWER));
}

/// A join the allowance does not hold is not owed, and the list rests with the runs it
/// has until a commit refused for room takes them all.
#[test]
fn a_join_the_allowance_does_not_hold_leaves_the_list_at_rest() {
    assert_eq!(rests_unjoined(Defect::None), Ok((false, 0..4, 4)));
}

const WENT_ON: &str = "a handle went on with its job behind a slice refused for space";

/// A slice's bytes are one write, and the job has moved past them when the write is
/// made, so a refusal of that write must stop the handle. The join of three runs is
/// refused the write of its third slice by a disk with no room. The room then comes
/// back: a maintenance call and a commit through the same handle answer the same
/// refusal, nothing is published, and the next open reads every acknowledged row, those
/// of the live log included.
fn slice_refused_for_space(defect: Defect) -> Result<Refusal, &'static str> {
    let mut driver = directory(TestHost::default(), defect);
    driver.inner.options.slice_bytes = 4_096;
    let disk = driver.prepare(Path::new(DIR));
    let mut store = driver.open(Path::new(DIR), 1).unwrap();
    for run in 0..3 {
        store
            .commit(&rows(run * 50, 50), Durability::Strict)
            .unwrap();
        assert!(store.choose_job(Chosen::Flush(0)));
        while {
            serve(&disk, &store, true);
            store.maintain().unwrap()
        } {}
    }
    store.commit(&rows(150, 10), Durability::Strict).unwrap();
    assert!(store.choose_job(Chosen::Join(3)));
    while store.merge.as_ref().is_none_or(|join| join.offset < 8_192) {
        serve(&disk, &store, true);
        assert_eq!(store.maintain(), Ok(true));
    }
    let before = (store.listed(), store.state.generation, disk.crash());
    driver.host.fill.always.set(true);
    let writes = driver.host.counts.get().writes;
    let refused = store.maintain().unwrap_err();
    assert_eq!(driver.host.counts.get().writes, writes + 1);
    assert_eq!(disk.crash(), before.2);
    driver.host.fill.always.set(false);
    for _ in 0..64 {
        serve(&disk, &store, true);
        let again = [
            store.maintain().map(drop),
            store.commit(&rows(160, 1), Durability::Strict),
        ];
        if again != [Err(refused.clone()), Err(refused.clone())] {
            println!("behind a slice refused with {refused:?} the handle answered {again:?}");
            return Err(WENT_ON);
        }
    }
    assert_eq!(
        (store.listed(), store.state.generation),
        (before.0, before.1)
    );
    drop(store);
    let store = driver.open(Path::new(DIR), 1).unwrap();
    assert!(reads(&store, 160) && store.runs.len() == 3);
    Ok(refused)
}

#[test]
fn a_slice_refused_for_space_stops_the_handle_and_publishes_nothing() {
    assert_eq!(slice_refused_for_space(Defect::None), Ok(Refusal::Full));
}

#[test]
fn seeded_handle_that_goes_on_behind_a_refused_slice_is_refused() {
    let went_on = slice_refused_for_space(Defect::RefusedSliceGoesOn);
    assert_eq!(went_on, Err(WENT_ON));
}
