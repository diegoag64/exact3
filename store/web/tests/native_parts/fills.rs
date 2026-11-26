//! Jobs chosen by format 1's level rules (LLP 1172.026.004 §5): a list of six runs, levels
//! by weight, the join of three and the flush that takes the newest level's leading runs
//! in a full list. Bytes written by parts against format 1's whole runs, the floor over a
//! history at fixed size, and the planner's and the cutter's counted work.
use super::super::{Families, Keys, Limits, Part, Plan, Seed};
use super::model::{self, bytes, held, key, Job, Log, Random, Row, Run};
use std::collections::BTreeMap;
use std::time::Instant;

struct Store {
    runs: Vec<Run>,
    log: BTreeMap<model::Key, Row>,
    logged: u64,
    families: Families,
    limits: Limits,
    /// The log's freeze, the first level's weight and the ratio between levels.
    rules: [u64; 3],
    seed: Seed,
    file: u32,
    /// Bytes format 1 writes, bytes parts write, bytes of older parts read to be written.
    whole: u64,
    written: u64,
    older: u64,
    jobs: usize,
}

impl Store {
    fn new(limits: Limits, rules: [u64; 3], families: Families, seed: Seed) -> Self {
        let (runs, log) = (Vec::new(), BTreeMap::new());
        let (logged, file, whole, written, older, jobs) = (0, 0, 0, 0, 0, 0);
        Self {
            runs,
            log,
            logged,
            families,
            limits,
            rules,
            seed,
            file,
            whole,
            written,
            older,
            jobs,
        }
    }

    fn put(&mut self, row: Row) -> Result<(), String> {
        self.logged += u64::from(row.charge);
        self.log.insert(row.key, row);
        if self.logged < self.rules[0] {
            return Ok(());
        }
        let place = loop {
            let small = self.small();
            match (self.runs.len() < 6, small) {
                (true, _) => break 0,
                (false, 0) => self.merge()?,
                (false, small) => break small,
            };
        };
        let log = Log(std::mem::take(&mut self.log).into_values().collect());
        self.whole += self.logged;
        self.logged = 0;
        self.job(Some(&log), 0, place)?;
        while self.due().is_some() {
            self.merge()?;
        }
        Ok(())
    }

    fn level(&self, run: &Run) -> u8 {
        let [_, first, ratio] = self.rules;
        u8::from(bytes(run) >= first) + u8::from(bytes(run) >= first * ratio)
    }

    fn small(&self) -> usize {
        self.runs
            .iter()
            .take_while(|run| self.level(run) == 0)
            .count()
    }

    /// The merge format 1 owes: the oldest pair whose newer run reached the level of the
    /// older, below the newest level's leading runs, or the join of three of those.
    fn due(&self) -> Option<(usize, usize)> {
        let (small, last) = (self.small(), self.runs.len().checked_sub(1)?);
        let level = |at: usize| self.level(&self.runs[at]);
        let pair = (0..last)
            .rev()
            .find(|&at| level(at) >= level(at + 1) && at + 1 >= small);
        pair.map(|from| (from, from + 2))
            .or((small >= 3).then_some((0, small)))
    }

    fn merge(&mut self) -> Result<(), String> {
        let (from, to) = self.due().ok_or("a full list owes no merge")?;
        self.job(None, from, to)
    }

    fn job(&mut self, log: Option<&Log>, from: usize, to: usize) -> Result<(), String> {
        let inputs: Vec<&Run> = self.runs[from..to].iter().collect();
        let lower: Vec<&Run> = self.runs[to..].iter().collect();
        self.whole += inputs.iter().map(|run| bytes(run)).sum::<u64>();
        let (families, limits, seed) = (&self.families, self.limits, self.seed);
        let job = Job {
            log,
            inputs: &inputs,
            lower: &lower,
            families,
            limits,
            seed,
        };
        let done = model::run(&job, &mut self.file);
        self.written += done.written;
        self.older += done.older;
        self.jobs += 1;
        self.runs.splice(from..to, [done.run]);
        self.occupancy()
    }

    /// Every run holds at most one part under the floor a family, so at most its bytes
    /// over the floor plus one part a family.
    fn occupancy(&self) -> Result<(), String> {
        for (at, run) in self.runs.iter().enumerate() {
            let mut small = BTreeMap::<usize, usize>::new();
            for h in run
                .iter()
                .filter(|h| u64::from(h.part.length) < self.limits.floor)
            {
                *small.entry(self.families.of(&h.part.first)).or_default() += 1;
            }
            let families = run
                .iter()
                .map(|h| self.families.of(&h.part.first) + 1)
                .max()
                .unwrap_or(0);
            let bound = bytes(run) / self.limits.floor + families as u64;
            if small.values().any(|&n| n > 1) || run.len() as u64 > bound {
                return Err(format!("job {}: run {at} holds {} parts, {small:?} under the floor by family, over {} bytes", self.jobs, run.len(), bytes(run)));
            }
        }
        Ok(())
    }
}

fn row(key: model::Key, version: u64, size: u32) -> Row {
    Row {
        key,
        version,
        delete: false,
        raw_bytes: size,
        charge: size,
    }
}

/// A fill of `rows` 200-byte rows, in order or scattered, under the default limits and
/// format 1's rules scaled to a 512 KiB log and levels at 2 and 8 MiB.
fn fill(rows: u64, scattered: bool, seed: Seed) -> Result<Store, String> {
    let mut store = Store::new(
        Limits::default(),
        [512 << 10, 2 << 20, 4],
        Families::default(),
        seed,
    );
    for n in 0..rows {
        let id = if scattered {
            n.wrapping_mul(0x9e37_79b9) & 0xffff_ffff
        } else {
            n
        };
        store.put(row(key(0, id), n, 200))?;
    }
    Ok(store)
}

#[test]
fn a_sequential_fill_moves_every_older_part_and_a_scattered_one_rewrites_as_format_1() {
    let sequential = fill(120_000, false, Seed::None).unwrap();
    println!(
        "sequential: {} jobs, {} bytes written against format 1's {}, {} of older parts",
        sequential.jobs, sequential.written, sequential.whole, sequential.older
    );
    assert_eq!(
        sequential.older, 0,
        "no byte outside the newest input is rewritten"
    );
    let scattered = fill(120_000, true, Seed::None).unwrap();
    let ratio = scattered.written as f64 / scattered.whole as f64;
    println!(
        "scattered: {} jobs, {} bytes written against format 1's {} ({ratio:.4})",
        scattered.jobs, scattered.written, scattered.whole
    );
    assert!(
        scattered.written * 100 <= scattered.whole * 104,
        "at most 4% above format 1"
    );
}

#[test]
fn seeded_merge_that_rewrites_every_older_part_is_refused() {
    let store = fill(120_000, false, Seed::RewriteAll).unwrap();
    assert!(store.older > 0);
    println!(
        "RewriteAll: a sequential fill rewrites {} bytes of older parts",
        store.older
    );
}

/// Overwrites of clusters and of single keys over two families at a fixed number of
/// keys, under limits scaled a hundredfold, with the floor checked after every job.
fn history(seed: Seed) -> Result<usize, String> {
    let families = Families::new(vec![key(1, 0).to_vec()]);
    let limits = Limits {
        cap: 2_560,
        floor: 530,
    };
    let mut store = Store::new(limits, [4_096, 16_384, 4], families, seed);
    let mut r = Random(11);
    let size = |n: u64| 20 + (n * 7919 % 200) as u32;
    for n in 0..4_000 {
        store.put(row(key((n % 2) as u8, n / 2), n, size(n / 2)))?;
    }
    for version in 4_000..40_000 {
        let (family, at) = (r.below(2) as u8, r.below(2_000));
        for n in at..(at + 1 + r.below(40) * r.below(2)).min(2_000) {
            store.put(row(key(family, n), version, size(n)))?;
        }
    }
    Ok(store.jobs)
}

#[test]
fn the_floor_holds_over_a_history_at_fixed_size() {
    println!(
        "{} jobs, each run at most one small part a family",
        history(Seed::None).unwrap()
    );
}

#[test]
fn seeded_floor_only_with_written_neighbours_is_refused_over_a_history() {
    println!(
        "FloorOnlyWritten: {}",
        history(Seed::FloorOnlyWritten).unwrap_err()
    );
}

/// One flush of `parts / 4` scattered log keys over three runs of `parts` parts in all
/// and `older` lower runs of as many each: counted work against the planner's and cutter's
/// laws, and the time beside it.
fn work(parts: u64, older: u64, seed: Seed) -> Result<String, String> {
    let (families, mut file) = (Families::default(), 0);
    let mut run = |offset: u64, count: u64| -> Run {
        let part = |p: u64| {
            (0..4)
                .map(|i| row(key(0, (p * 4 + i) * 8 + offset), 1, 20_000))
                .collect()
        };
        (0..count).map(|p| held(part(p), &mut file)).collect()
    };
    let mut inputs: Vec<Run> = (0..3).map(|i| run(i, parts / 3)).collect();
    let lower: Vec<Run> = (0..older).map(|i| run(3 + i, parts)).collect();
    // A disjoint suffix beyond the lower runs exercises moves and passes every lower part.
    inputs[0].extend(run(parts * 32, parts / 4));
    let log = (0..parts / 4).map(|n| {
        let key = key(0, n * 97 % (parts * 32));
        (key, row(key, 9, 200))
    });
    let log = Log(log.collect::<BTreeMap<_, _>>().into_values().collect());
    let (inputs, lower): (Vec<&Run>, Vec<&Run>) = (inputs.iter().collect(), lower.iter().collect());
    let job = Job {
        log: Some(&log),
        inputs: &inputs,
        lower: &lower,
        families: &families,
        limits: Limits::default(),
        seed,
    };
    let metas: Vec<Vec<Part>> = inputs.iter().map(|run| model::metas(run)).collect();
    let metas: Vec<&[Part]> = metas.iter().map(Vec::as_slice).collect();
    let started = Instant::now();
    let mut plan = Plan::new(Some(&log as &dyn Keys), &metas, &families);
    let steps = std::iter::from_fn(|| plan.next(|_| true)).count();
    let planned = started.elapsed().as_micros();
    let started = Instant::now();
    let done = model::run(&job, &mut file);
    let micros = started.elapsed().as_micros();
    let (keys, all) = (
        log.0.len() as u64,
        inputs.iter().map(|r| r.len() as u64).sum::<u64>(),
    );
    // Each input part once, and each log key once with a step an input.
    let plan = all + keys * (1 + 3);
    // Each row and move a step a lower run plus its own, and each lower part passed once.
    let rows = done.cut_rows;
    let moves = done.moved.len() as u64;
    let lower_parts = lower.iter().map(|run| run.len() as u64).sum::<u64>();
    let cut = (1 + older) * (rows + moves) + lower_parts;
    let mut over = Vec::new();
    if rows < parts * 4 || moves < parts / 4 {
        over.push(format!(
            "the cutter fixture reached only {rows} rows and {moves} moves"
        ));
    }
    if done.plan_work > plan {
        over.push(format!(
            "the plan counts {} steps over its law's {plan}",
            done.plan_work
        ));
    }
    if done.cut_work > cut {
        over.push(format!(
            "the cutter counts {} steps over its law's {cut}",
            done.cut_work
        ));
    }
    if !over.is_empty() {
        return Err(format!(
            "{all} input parts, {keys} log keys, {older} lower runs: {}",
            over.join("; ")
        ));
    }
    Ok(format!("{all} input parts, {keys} log keys, {rows} cutter rows, {moves} moves, {older} lower runs with {lower_parts} parts: plan {} of {plan} steps, cutter {} of {cut}, {steps} components planned in {planned} µs, the job run in {micros} µs", done.plan_work, done.cut_work))
}

#[test]
fn planning_and_cutting_work_is_within_its_law_at_two_sizes() {
    let mut refusals = Vec::new();
    for older in [1, 3, 5] {
        for parts in [2_000 / 8, 2_000] {
            match work(parts, older, Seed::None) {
                Ok(reading) => println!("{reading}"),
                Err(refusal) => refusals.push(refusal),
            }
        }
    }
    assert!(refusals.is_empty(), "{}", refusals.join("\n"));
}

#[test]
fn seeded_planner_and_cutter_that_scan_every_part_at_each_key_are_refused() {
    let refusal = work(250, 5, Seed::ScanGaps).unwrap_err();
    assert!(
        refusal.contains("plan counts") && refusal.contains("cutter counts"),
        "{refusal}"
    );
    println!("ScanGaps: {refusal}");
}
