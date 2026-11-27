//! A store the checks run jobs on: rows in parts in runs, a job executed through the plan
//! and the cutter as a writer would, and the plain model that merges whole runs.
use super::super::{Cutter, Families, Keys, Limits, Out, Part, Plan, Seed, Source, Step};
use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;

pub(super) type Key = [u8; 9];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Row {
    pub key: Key,
    pub version: u64,
    pub delete: bool,
    pub raw_bytes: u32,
    pub charge: u32,
}

/// A part and the rows it holds.
#[derive(Clone)]
pub(super) struct Held {
    pub part: Part,
    pub rows: Rc<[Row]>,
}

pub(super) type Run = Vec<Held>;

/// A frozen log: rows ascending, one a key.
pub(super) struct Log(pub Vec<Row>);

impl Keys for Log {
    fn count(&self) -> usize {
        self.0.len()
    }

    fn key(&self, at: usize) -> &[u8] {
        &self.0[at].key
    }
}

pub(super) fn key(family: u8, n: u64) -> Key {
    let mut key = [family; 9];
    key[1..].copy_from_slice(&n.to_be_bytes());
    key
}

/// A part of `rows`, ascending, at the next address of file `file`.
pub(super) fn held(rows: Vec<Row>, file: &mut u32) -> Held {
    *file += 1;
    let (mut stretch, mut run) = (0, 0);
    for row in &rows {
        run = if row.delete { run + 1 } else { 0 };
        stretch = stretch.max(run);
    }
    let part = Part {
        file: *file,
        offset: 0,
        length: rows.iter().map(|r| r.charge).sum(),
        checksum: *file,
        first: rows[0].key.to_vec(),
        last: rows[rows.len() - 1].key.to_vec(),
        rows: rows.len() as u64,
        deletes: rows.iter().filter(|r| r.delete).count() as u64,
        stretch,
        leading_deletes: rows.iter().take_while(|r| r.delete).count() as u64,
        trailing_deletes: rows.iter().rev().take_while(|r| r.delete).count() as u64,
        ..Part::default()
    };
    Held {
        part,
        rows: rows.into(),
    }
}

pub(super) fn bytes(run: &Run) -> u64 {
    run.iter().map(|h| u64::from(h.part.length)).sum()
}

pub(super) fn metas(run: &Run) -> Vec<Part> {
    run.iter().map(|h| h.part.clone()).collect()
}

/// One job: the log or none, the input runs newest first, the runs older than its output.
pub(super) struct Job<'a> {
    pub log: Option<&'a Log>,
    pub inputs: &'a [&'a Run],
    pub lower: &'a [&'a Run],
    pub families: &'a Families,
    pub limits: Limits,
    pub seed: Seed,
}

/// What a job wrote.
#[derive(Default)]
pub(super) struct Done {
    pub run: Run,
    pub moved: Vec<(usize, usize)>,
    /// Bytes of parts written; of input parts older than the newest input read to be
    /// written; and the planner's and the cutter's counted work.
    pub written: u64,
    pub older: u64,
    pub plan_work: u64,
    pub cut_work: u64,
    pub cut_rows: u64,
    pub joined: usize,
    pub split: usize,
    pub rewrites: usize,
}

pub(super) fn run(job: &Job, file: &mut u32) -> Done {
    let inputs: Vec<Vec<Part>> = job.inputs.iter().map(|run| metas(run)).collect();
    let lower: Vec<Vec<Part>> = job.lower.iter().map(|run| metas(run)).collect();
    let inputs: Vec<&[Part]> = inputs.iter().map(Vec::as_slice).collect();
    let lower: Vec<&[Part]> = lower.iter().map(Vec::as_slice).collect();
    let oldest = job.lower.is_empty();
    // The newest input is the log where there is one, and the first run otherwise.
    let newest = if job.log.is_some() { usize::MAX } else { 0 };
    let mut plan = Plan::new(job.log.map(|log| log as &dyn Keys), &inputs, job.families);
    plan.seed = job.seed;
    let mut cut = Cutter::new(job.limits, job.families, &lower);
    cut.seed = job.seed;
    let (mut done, mut rows) = (Done::default(), VecDeque::new());
    while let Some(step) = plan.next(|_| !oldest) {
        match step {
            Step::Move(input, index) => {
                cut.moved(input, index, &inputs[input][index]);
                done.moved.push((input, index));
            }
            Step::Rewrite { log, parts } => {
                done.rewrites += usize::from(parts.len() + usize::from(!log.is_empty()) > 1);
                let mut merged: BTreeMap<Key, (usize, Row)> = BTreeMap::new();
                let mut put = |rank: usize, row: &Row| {
                    let entry = merged.entry(row.key).or_insert((rank, *row));
                    if rank < entry.0 {
                        *entry = (rank, *row);
                    }
                };
                for row in job.log.map_or(&[][..], |l| &l.0[log]) {
                    put(0, row);
                }
                for &(input, index) in &parts {
                    for row in job.inputs[input][index].rows.iter() {
                        put(input + 1, row);
                    }
                    if input != newest {
                        done.older += u64::from(inputs[input][index].length);
                    }
                }
                for (_, row) in merged.into_values().filter(|(_, r)| !(oldest && r.delete)) {
                    cut.row(&row.key, row.charge.into());
                    done.cut_rows += 1;
                    rows.push_back(row);
                }
            }
        }
        write(&mut cut, &mut rows, job, newest, &mut done, file);
    }
    cut.finish();
    write(&mut cut, &mut rows, job, newest, &mut done, file);
    assert!(rows.is_empty(), "every row given to the cutter is written");
    done.plan_work = plan.work;
    done.cut_work = cut.work;
    done
}

/// Writes what the cutter has decided, as a writer would.
fn write(
    cut: &mut Cutter,
    rows: &mut VecDeque<Row>,
    job: &Job,
    newest: usize,
    done: &mut Done,
    file: &mut u32,
) {
    while let Some(out) = cut.take() {
        let (from, split) = match out {
            Out::Move(input, index) => {
                done.run.push(job.inputs[input][index].clone());
                continue;
            }
            Out::Write { from, split } => (from, split),
        };
        let mut all = Vec::new();
        for source in from {
            match source {
                Source::Rows(n) => all.extend(rows.drain(..n)),
                Source::Part(input, index) => {
                    done.joined += 1;
                    let held = &job.inputs[input][index];
                    all.extend(held.rows.iter().copied());
                    if input != newest {
                        done.older += u64::from(held.part.length);
                    }
                }
            }
        }
        done.written += all.iter().map(|r| u64::from(r.charge)).sum::<u64>();
        let mut at = all.len();
        if let Some(split) = split {
            done.split += 1;
            let mut before = 0;
            at = 0;
            while at < all.len() && before < split {
                let row = all[at];
                let charge = if job.seed == Seed::SplitRawBytes {
                    row.raw_bytes
                } else {
                    row.charge
                };
                before += u64::from(charge);
                at += 1;
            }
        }
        let second = all.split_off(at);
        for rows in [all, second].into_iter().filter(|r| !r.is_empty()) {
            done.run.push(held(rows, file));
        }
    }
}

/// The plain model: every input merged whole, the newest version of a key winning, and
/// deletes dropped where the output is the oldest run.
pub(super) fn model(job: &Job) -> BTreeMap<Key, Row> {
    let mut merged = BTreeMap::new();
    let runs = job
        .inputs
        .iter()
        .flat_map(|run| run.iter().flat_map(|h| h.rows.iter()));
    for row in job.log.iter().flat_map(|log| log.0.iter()).chain(runs) {
        merged.entry(row.key).or_insert(*row);
    }
    if job.lower.is_empty() {
        merged.retain(|_, row| !row.delete);
    }
    merged
}

/// A splitmix64 sequence.
pub(super) struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
}
