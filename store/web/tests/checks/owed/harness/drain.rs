//! What an offline spell and its drain write (LLP 1172.026.004 §5), read at the defaults
//! on the harness's store. Online, an edit puts the outbox entry of its sequence and
//! deletes the one before it: a queue of one. Offline it only puts, so the outbox grows
//! by an entry an edit. Back online the outbox drains: strict commits that delete its
//! entries in key order, a few at a time, and nothing else.
//!
//! Edits are committed as the write law's checks commit them, relaxed with every
//! twentieth strict, and each commit is followed by at most eight maintenance calls. No
//! range is read inside a case but where a case asks for one, since a range that passes
//! a run's deletes can leave that run owing: live bytes are counted from the edits and
//! compared with a range once the case has been read.
use super::*;

/// Names the cases the study reads, separated by spaces, each `rows:spell:deletes:what`
/// (see `Case::run`), behind an optional `j<threads>`:
/// `EXACT_STORE_DRAIN="j6 64000:3000:10:d 512000:30000:1:dl" cargo test --release -p
/// exact-store-web study_an_offline_spell -- --ignored --nocapture` prints a line for
/// each phase of each case.
const VAR: &str = "EXACT_STORE_DRAIN";
/// The key and the value of an outbox entry, and the edits of a life after a drain.
const ENTRY: u64 = 16 + 40;
const LIFE: u64 = 30_000;

/// What one part of a case cost: the spell, the drain, or the life after it.
#[derive(Clone, Debug, Default, PartialEq)]
struct Phase {
    commits: u64,
    committed: u64,
    written: u64,
    /// Freezes, joins of the newest level's runs and merges between levels begun, those
    /// of the merges that a run owed for its level, and the bytes the joins and the
    /// merges wrote.
    flushes: u64,
    joins: u64,
    downs: u64,
    levels: u64,
    joined: u64,
    merged: u64,
    /// The times a publication replaced the oldest run, and the bytes of those runs.
    oldest: u64,
    down: u64,
    /// The most runs listed, and bytes in files over live bytes, in thousandths, at the
    /// most behind a commit and at rest.
    most: usize,
    peak: u64,
    rest: u64,
    /// The most entries a range of the outbox's head stepped over and did not return.
    passed: u64,
    /// Each merge between levels: the commit it began behind, its place in the list,
    /// the rules that owed it (`L` its level, `S` its stretch, `C` its count) and the
    /// newer run's deletes and stretch.
    why: Vec<String>,
}

struct Case {
    rig: Rig,
    rows: u64,
    versions: Vec<u32>,
    /// The edits made, the live bytes, and the outbox: it holds the entries of the
    /// sequences from `head` to `end`, which the drain deletes, and the last one put.
    edits: u64,
    live: u64,
    head: u64,
    end: u64,
    log: FileNumber,
    merge: Option<(FileNumber, bool, u64)>,
    phase: Phase,
    /// What the handle had written, and the oldest run's writes, when the phase began.
    before: (u64, u64, u64),
}

impl Case {
    fn new(files: &Files, rows: u64, live: u64, defect: Defect) -> Self {
        let options = Options::default();
        let rig = Rig::new(files, options, rule(defect, options));
        Self {
            log: rig.store.live(),
            rig,
            rows,
            versions: vec![0; rows as usize],
            edits: 0,
            head: rows - 1,
            end: rows - 1,
            live,
            merge: None,
            phase: Phase::default(),
            before: (0, 0, 0),
        }
    }

    /// One maintenance call, and what it began or wrote.
    fn call(&mut self) -> bool {
        let more = self.rig.call();
        let (store, phase) = (&self.rig.store, &mut self.phase);
        phase.flushes += u64::from(store.live() != self.log);
        self.log = store.live();
        phase.most = phase.most.max(store.runs.len());
        let merge = store.merge.as_ref().map(|merge| {
            let inputs = &store.runs[merge.job.from..merge.job.to];
            let join = inputs.iter().all(|run| store.level(run) == 0);
            (merge.file, join, merge.offset)
        });
        if let Some((file, join, offset)) = merge {
            let before = match self.merge {
                Some((last, _, before)) if last == file => before,
                _ => {
                    phase.joins += u64::from(join);
                    phase.downs += u64::from(!join);
                    phase.levels += u64::from(!join && by_level(store));
                    // Each that takes the oldest run, and the first twelve of the others.
                    let oldest = store.merge.as_ref().unwrap().job.to == store.runs.len();
                    if !join && (oldest || phase.why.len() < 12) {
                        phase.why.push(why(store, phase.commits));
                    }
                    0
                }
            };
            *(if join {
                &mut phase.joined
            } else {
                &mut phase.merged
            }) += offset - before;
        }
        self.merge = merge;
        more
    }

    fn commit(&mut self, edits: Vec<Operation>, strict: bool) {
        let batch = Batch::new(edits).unwrap();
        let bytes = |(key, value): (&[u8], Option<&[u8]>)| key.len() + value.map_or(0, <[u8]>::len);
        self.phase.committed += batch.entries().map(bytes).sum::<usize>() as u64;
        self.phase.commits += 1;
        let mode = [Durability::Relaxed, Durability::Strict][usize::from(strict)];
        while let Err(refusal) = self.rig.store.commit(&batch, mode) {
            assert_eq!(refusal, Refusal::Busy);
            self.call();
        }
        for _ in 0..CALLS {
            if !self.call() {
                break;
            }
        }
        self.phase.peak = self.phase.peak.max(self.ratio());
    }

    fn ratio(&self) -> u64 {
        let disk: usize = self.rig.volume.bytes.borrow().values().map(Vec::len).sum();
        disk as u64 * 1000 / self.live
    }

    /// The harness's edit of a scattered row: `online` it deletes the outbox entry
    /// before its own, and offline it does not.
    fn edit(&mut self, online: bool) {
        let (rows, edit) = (self.rows, self.edits);
        let at = ((edit.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 32) * rows) >> 32;
        let mut edits = edited(rows, at, self.versions[at as usize], edit);
        let last = Operation::Delete(outbox(rows + edit - 1));
        assert!(edits.last() == Some(&last));
        if !online {
            edits.pop();
            self.live += ENTRY;
            self.end = rows + edit;
        }
        self.versions[at as usize] += 1;
        self.edits += 1;
        self.commit(edits, self.edits.is_multiple_of(20));
    }

    /// One strict commit that deletes the outbox's first `deletes` entries, or as many
    /// as lie before its last. With `read` a range of as many entries from the head of
    /// the outbox's keys goes before it, as a reader with no cursor would send it.
    fn drain(&mut self, deletes: u64, read: bool) -> bool {
        let to = self.end.min(self.head + deletes);
        if read && to > self.head {
            let range = Range {
                lo: exact_store_api::Bound::Included(b"o"),
                limit: (to - self.head) as usize,
                ..ALL
            };
            let (mut first, before) = (None, self.rig.store.stepped.get());
            let mut visit = |key: &[u8], _: &[u8]| (first.get_or_insert(key.to_vec()), true).1;
            self.rig.store.range(range, &mut visit).unwrap();
            assert_eq!(first, Some(outbox(self.head)));
            let passed = (self.rig.store.stepped.get() - before) as u64 - (to - self.head);
            self.phase.passed = self.phase.passed.max(passed);
        }
        let edits: Vec<_> = (self.head..to)
            .map(|at| Operation::Delete(outbox(at)))
            .collect();
        self.live -= ENTRY * (to - self.head);
        self.head = to;
        if edits.is_empty() {
            return false;
        }
        self.commit(edits, true);
        true
    }

    /// A new handle over the files at rest, as a worker that starts again finds them:
    /// its runs have no writer's count of a stretch.
    fn reopen(&mut self) {
        self.rig.reopen();
        (self.before.0, self.merge) = (0, None);
        self.log = self.rig.store.live();
    }

    /// Maintenance until it owes nothing, and the phase that ends there.
    fn rest(&mut self, name: &str, label: &str) -> Phase {
        let disk: usize = (self.rig.volume.bytes.borrow().values())
            .map(Vec::len)
            .sum();
        let most = 256 + 8 * disk / self.rig.store.options.slice_bytes;
        let rested = (0..most).any(|_| !self.call());
        assert!(rested, "{RESTLESS}: {most} maintenance calls");
        self.rig.volume.serve(&self.rig.store);
        let now = (
            self.rig.store.written().maintained,
            self.rig.cost.oldest,
            self.rig.cost.down,
        );
        let mut phase = std::mem::take(&mut self.phase);
        phase.written = now.0 - self.before.0;
        (phase.oldest, phase.down) = (now.1 - self.before.1, now.2 - self.before.2);
        phase.rest = self.ratio();
        self.before = now;
        println!(
            "{label} {name}: commits={} committed={} written={} per={:.2} flushes={} \
             joins={} joined={} downs={} merged={} oldest={} down={} most={} peak={} \
             rest={} passed={} why={:?} runs={:?} outbox={:?}",
            phase.commits,
            phase.committed,
            phase.written,
            phase.written as f64 / phase.committed.max(1) as f64,
            phase.flushes,
            phase.joins,
            phase.joined,
            phase.downs,
            phase.merged,
            phase.oldest,
            phase.down,
            phase.most,
            phase.peak,
            phase.rest,
            phase.passed,
            phase.why,
            listed(&self.rig.store),
            self.held(),
        );
        phase
    }

    /// Where the outbox's entries are: for each listed run, newest first, its level and
    /// the outbox's puts and deletes it holds; and last the puts no run holds, which
    /// are in the logs or were dropped with their deletes. A newer run's delete hides
    /// an older run's put, and both are counted.
    fn held(&self) -> Vec<(u8, u64, u64)> {
        let store = &self.rig.store;
        let tail = self.rows + self.edits - 1;
        let keys: Vec<_> = (self.rows - 1..=tail).map(outbox).collect();
        let mut puts = 0;
        let mut held: Vec<_> = (store.runs.iter())
            .map(|run| {
                let mut asked: Vec<_> = keys.iter().map(|key| key.as_slice()).zip(0..).collect();
                let mut answers = vec![None; keys.len()];
                let files = &mut *store.files.borrow_mut();
                run.points(
                    files,
                    &mut asked,
                    &mut answers,
                    None,
                    #[cfg(unix)]
                    crate::run::read_with!(run, read_points, Defect::None),
                    Defect::None,
                )
                .unwrap();
                let put = answers.iter().flatten().count() as u64;
                let found = asked.iter().filter(|ask| ask.1 == crate::run::HELD).count();
                puts += put;
                (store.level(run), put, found as u64 - put)
            })
            .collect();
        held.push((u8::MAX, keys.len() as u64 - puts, 0));
        held
    }

    /// The case as read: no drained key is returned, the outbox holds its entries from
    /// the head, and the live bytes are those the edits counted.
    fn check(&self) {
        let store = &self.rig.store;
        let tail = self.rows + self.edits - 1;
        for at in self.rows - 1..=tail {
            let held = (self.head..self.end).contains(&at) || at == tail;
            assert_eq!(store.get(&outbox(at)).unwrap().is_some(), held, "{at}");
        }
        let (mut live, mut entries) = (0, 0);
        let mut count = |key: &[u8], value: &[u8]| {
            live += (key.len() + value.len()) as u64;
            entries += u64::from(key[0] == b'o');
            true
        };
        store.range(ALL, &mut count).unwrap();
        assert_eq!((live, entries), (self.live, self.end - self.head + 1));
    }

    /// One case, named `rows:spell:deletes:what`. `spell` offline edits and a rest; then
    /// by the letters of `what`: `o`, the spell's edits are online ones; `d`, the drain
    /// in commits of `deletes` and a rest; `m`, a drain commit and an online edit in turn
    /// until the outbox holds one entry, and a rest; `l`, `LIFE` online edits and a
    /// rest; `r`, each drain commit behind a range of the outbox's head; `n`, no rest
    /// between the spell and the drain; `x`, a new handle behind the spell's rest; `c`,
    /// under the seeded rule by which a run owes for the count of its deletes and never
    /// for a stretch. Returns each phase read.
    fn run(files: &Files, live: u64, name: &str, defect: Defect) -> Vec<(String, Phase)> {
        let mut parts = name.split(':');
        let mut number = || parts.next().unwrap().parse::<u64>().unwrap();
        let (rows, spell, deletes) = (number(), number(), number());
        let what = parts.next().unwrap();
        let has = |letter: char| what.contains(letter);
        let mut case = Self::new(files, rows, live, defect);
        let mut phases = Vec::new();
        if spell > 0 {
            for _ in 0..spell {
                case.edit(has('o'));
            }
            if !has('n') {
                phases.push(("spell".to_owned(), case.rest(name, "spell")));
            }
            if has('x') {
                case.reopen();
            }
        }
        if has('d') {
            while case.drain(deletes, has('r')) {}
            phases.push(("drain".to_owned(), case.rest(name, "drain")));
        }
        if has('m') {
            while case.drain(deletes, has('r')) {
                case.edit(true);
            }
            phases.push(("mixed".to_owned(), case.rest(name, "mixed")));
        }
        if has('l') {
            for _ in 0..LIFE {
                case.edit(true);
            }
            phases.push(("life".to_owned(), case.rest(name, "life")));
        }
        case.check();
        phases
    }
}

/// The rules that owe the merge between levels in flight, read as it begins.
fn why(store: &WebStore<Volume>, commit: u64) -> String {
    let job = store.merge.as_ref().unwrap().job;
    let (run, next) = (&store.runs[job.from], &store.runs[job.from + 1]);
    let options = &store.options;
    let level = by_level(store);
    let stretch = run.adjacent.get() > options.level_deletes;
    let count = run.deletes > share(next.rows, *options);
    let rules: String = [(level, 'L'), (stretch, 'S'), (count, 'C')]
        .iter()
        .filter_map(|(owes, letter)| owes.then_some(*letter))
        .collect();
    format!(
        "c{commit}:{}-{}/{}:{rules}:{}/{}",
        job.from,
        job.to,
        store.runs.len(),
        run.deletes,
        run.adjacent.get()
    )
}

/// Whether the newer run of the merge in flight has reached the level of the run after
/// it: the newest level's runs filled it.
fn by_level(store: &WebStore<Volume>) -> bool {
    let job = store.merge.as_ref().unwrap().job;
    store.level(&store.runs[job.from]) >= store.level(&store.runs[job.from + 1])
}

/// The live bytes of a filled store: its keys and values, by a range of a handle of
/// its own.
fn live(files: &Files) -> u64 {
    let rig = Rig::new(files, never_frozen(), RULE);
    let mut live = 0;
    let mut count = |key: &[u8], value: &[u8]| (live += (key.len() + value.len()) as u64, true).1;
    rig.store.range(ALL, &mut count).unwrap();
    live
}

const OVER: &str = "a drain began more merges between levels than its law";
const JOINED: &str = "a drain's flush was followed by more than one join";

/// The entries of a freeze: a drain in strict commits of 8 deletes or more freezes by
/// its entries, so each of its flushes holds this many deletes or more in one stretch.
const FREEZE: u64 = 8_192;

/// What a drain may write (W10), in counts of the case. The workload is the entries the
/// drain deletes, D, in strict commits of 8 or more, behind a spell at rest. The work
/// counted is the merges between levels the drain begins, each of which writes the whole
/// of the run below, and the joins of the newest level beside the drain's flushes.
///
/// The line is where the newest level fills: its runs reach 8 MiB of run files, in the
/// spell or in a join the drain makes of them with its first flush, which is read as a
/// merge between levels that a run owed for its level. That merge takes the queue's
/// entries into the run below before their deletes. Each delete is then of a key that
/// run holds and is written, a flush holds a freeze of them in one stretch and owes its
/// merge, and the drain begins at most D / 8,192 merges and one more, for the flush
/// that the entries the spell left in the log cut short. Under the line the deletes
/// meet their puts above the run below: the drain begins no merge between levels and
/// makes at most a join a flush. The owner that deletes an entry a commit freezes by
/// extent at 1,025 commits, and three such flushes joined owe: a merge for each 3,075.
fn drain_law(spell: &Phase, drain: &Phase) -> Result<(), String> {
    let deleted = drain.committed / 16;
    let past = spell.levels + drain.levels > 0;
    let allowed = [0, deleted / FREEZE + 1][usize::from(past)];
    if drain.downs > allowed {
        return Err(format!(
            "{OVER}: {} for {deleted} entries, where it allows {allowed}",
            drain.downs
        ));
    } else if !past && drain.joins > drain.flushes {
        return Err(JOINED.into());
    }
    Ok(())
}

/// The law at 64,000 rows, where the run below the newest level is the oldest, so that
/// each merge the drain begins is a write of the oldest run. Spells of 3,000, 10,000 and
/// 12,000 edits rest under the line and stay there; one of 13,000 rests under it and its
/// drain's first flush fills the level; those of 14,000, 30,000 and 120,000 are past it.
/// Each is drained in commits of 8, 10 and 100 deletes. Two seeds. The owner that
/// deletes an entry a commit behind 30,000 edits: nine merges where the law allows four.
/// And the writer that keeps every delete while a run is behind its output, under the
/// line: its join holds the drain's deletes one after another, more than a run may
/// keep, and owes the merge into the oldest run.
#[test]
#[ignore = "hourly: an offline spell and its drain at 64,000 rows"]
fn hourly_a_drain_keeps_its_law_in_entries_on_both_sides_of_the_line() {
    let began = std::time::Instant::now();
    let files = filled(64_000);
    let live = live(&files);
    let read = |name: &str, defect: Defect| {
        let phases = Case::run(&files, live, name, defect);
        assert_eq!(phases.len(), 2, "{name}");
        let [spell, drain] = [0, 1].map(|phase| phases[phase].1.clone());
        (drain_law(&spell, &drain), spell, drain)
    };
    // Each spell, the merges between levels it makes for its level, and whether its
    // drain makes one for the level too.
    let spells = [
        (3_000, 0, 0),
        (10_000, 0, 0),
        (12_000, 0, 0),
        (13_000, 0, 1),
        (14_000, 1, 0),
        (30_000, 2, 0),
        (120_000, 9, 0),
    ];
    let cases: Vec<_> = (spells.iter())
        .flat_map(|spell| [8, 10, 100].map(|deletes| (*spell, deletes)))
        .collect();
    let next = AtomicUsize::new(0);
    let failed = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..6 {
            scope.spawn(|| {
                while let Some(&((edits, filled, fills), deletes)) =
                    cases.get(next.fetch_add(1, Ordering::Relaxed))
                {
                    let name = format!("64000:{edits}:{deletes}:d");
                    let (law, spell, drain) = read(&name, Defect::None);
                    let past = filled + fills > 0;
                    let mut wrong = law.err();
                    if (spell.levels, drain.levels) != (filled, fills) {
                        let levels = (spell.levels, drain.levels);
                        wrong = Some(format!("merges for a level, {levels:?}"));
                    } else if drain.oldest != drain.downs || past != (drain.downs > 0) {
                        let wrote = (drain.oldest, drain.downs);
                        wrong = Some(format!("the oldest run was written {wrote:?} times"));
                    }
                    if let Some(wrong) = wrong {
                        failed.lock().unwrap().push(format!("{name}: {wrong}"));
                    }
                }
            });
        }
    });
    assert_eq!(failed.into_inner().unwrap(), Vec::<String>::new());
    let (law, _, seeded) = read("64000:30000:1:d", Defect::None);
    let refusal = law.unwrap_err();
    println!("{refusal}");
    let allows = format!("{OVER}: 9 for 30000 entries, where it allows 4");
    assert_eq!((refusal, seeded.oldest), (allows, 9));
    let (law, spell, seeded) = read("64000:3000:1:d", Defect::DeletesKeptToOldest);
    let refusal = law.unwrap_err();
    println!("{refusal}");
    assert!(refusal.starts_with(OVER) && refusal.ends_with("where it allows 0"));
    assert!(spell.downs + seeded.levels == 0 && seeded.oldest > 0);
    println!("the drain's law at 64,000 rows: {:?}", began.elapsed());
}

/// The study's cases, each in a thread of its own: what `VAR` names, or nothing.
#[test]
#[ignore = "a study: the cases EXACT_STORE_DRAIN names, at the defaults"]
fn study_an_offline_spell_and_its_drain() {
    let Some(named) = std::env::var_os(VAR) else {
        return;
    };
    let named = named.into_string().unwrap();
    let mut names: Vec<&str> = named.split_whitespace().collect();
    let threads = match names.first().and_then(|first| first.strip_prefix('j')) {
        Some(threads) => (names.remove(0), threads.parse().unwrap()).1,
        None => 10,
    };
    let rows = |name: &&str| name.split(':').next().unwrap().parse::<u64>().unwrap();
    let sizes: BTreeSet<u64> = names.iter().map(rows).collect();
    let stores: BTreeMap<u64, (Files, u64)> = std::thread::scope(|scope| {
        let fills: Vec<_> = (sizes.iter())
            .map(|&rows| scope.spawn(move || (rows, filled(rows))))
            .collect();
        let filled = fills.into_iter().map(|fill| fill.join().unwrap());
        filled
            .map(|(rows, files)| (rows, (live(&files), files)))
            .map(|(rows, (live, files))| (rows, (files, live)))
            .collect()
    });
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                while let Some(name) = names.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let (files, live) = &stores[&rows(name)];
                    let counts = usize::from(name.ends_with('c'));
                    let defect = [Defect::None, Defect::OwesByCount][counts];
                    Case::run(files, *live, name, defect);
                }
            });
        }
    });
}
