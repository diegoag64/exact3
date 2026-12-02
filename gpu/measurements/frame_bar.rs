//! The judge of the Vulkan executor's frame bar (LLP 1187 §3), which counts work and not
//! time. Each workload of each process is judged by the cycles its frame thread was counted
//! for, in user mode, this executor's over the reference's, both taken with the thread held
//! to the most capable core it may run on.
//!
//! What the judge trusts: the record is the output of this repository's reading, taken
//! whole from one sitting, and the judge does not defend against a record edited by hand.
//! What it defends against is a reading that is incomplete, interrupted, contradictory or
//! taken on a machine that cannot answer the question. Every row the bar rests on must be
//! present, of its form, complete and consistent with every other row that speaks of the
//! same thing; anything else is unread, with the reason, and no row of the bar's own kinds
//! is a panic. So a record whose two executors' names were exchanged by hand, in its
//! blocks and its count alike, is outside what the judge can refuse.
//!
//! The bar rests on six kinds of row, tab-separated, each named for its process:
//!
//! - `# cores`, the cores the thread may run on, the evidence of which is the most capable
//!   (each core's capacity; a hybrid processor's two lists of cores; a symmetric machine's
//!   cores, alike in greatest frequency, processor identity and cache sizes; or that the
//!   thread may run on a single core), and the core a held set is held to.
//! - `# counters`, whether the thread's cycles counter opened, and its instructions'.
//! - `held`, a workload, then a frame row's cells for the same blocks taken with the thread
//!   held, then `core` and the core; or `not read:` and why.
//! - `counted`, a workload and `free` or `held`, then `vulkan` and `wgpu`, each with the
//!   median, least and most over that executor's blocks of the cycles a block was counted
//!   for, whole numbers but for a median that ends `.5`; then `blocks` and the blocks an
//!   executor, and `frames` and the frames a block. Or `none:` and why.
//! - `# block`, a workload, `held`, an executor's name and the block's number, then 21
//!   readings (`gpu/vulkan/tests/support/processor.rs`), of which the judge reads the
//!   core at the block's two ends, the frames that ended on each core, the times the core
//!   changed, and `cycles` with the count, the nanoseconds the counter ran and the
//!   nanoseconds it was enabled.
//! - `# complete`, the last row a process prints, once it has finished.
//!
//! A held set is judged where its `counted` row is what its `# block` rows give, joined by
//! the executors' names: the declared blocks of each, every one of the declared frames on
//! the core the `held` row names, counted for a number of cycles greater than nothing by a
//! counter that ran for all the time it was enabled, in a process whose `# counters` row
//! says that counter opened, whose `# cores` row names the same core and establishes it as
//! the most capable, and whose rows end with its completion row. The medians are kept
//! whole and compared by multiplication; only what is printed is rounded. The free set's
//! count, the processor time of either set, the instructions, the thread counts and the
//! process's times are in the record beside the bar, and no bar reads them.

/// The share of the reference's counted cycles a frame of the Vulkan executor may reach, on
/// either workload (§3): this many of that many.
pub const WORK_OF: [u128; 2] = [85, 100];

/// The blocks an executor's set holds, and the frames of a block (§3).
pub const BLOCKS: usize = 24;
pub const FRAMES: u32 = 100;

/// This executor and the reference, as the rows name them.
pub const EXECUTORS: [&str; 2] = ["vulkan", "wgpu"];

/// The one-minute load over which a set is no reading.
const MAX_LOAD: f64 = 40.;

/// What the frame bar finds of one workload in one process.
#[derive(Clone, Debug, PartialEq)]
pub enum Work {
    /// Twice the median, over each executor's blocks, of the cycles a block of the held set
    /// was counted for: this executor's, then the reference's. Both sets were held to
    /// `core`.
    Counted { cycles: [u128; 2], core: usize },
    /// The bar is unread, and why. It is neither met nor missed.
    Unread(String),
}

/// A median that was kept as its double, as it is printed: whole, or ending `.5`.
fn halved(twice: u128) -> String {
    let half = if twice % 2 == 1 { ".5" } else { "" };
    format!("{}{half}", twice / 2)
}

impl Work {
    /// Whether the bar is met, or `None` where it is unread: this executor's median times
    /// the whole against the reference's times the share, in whole numbers.
    pub fn met(&self) -> Option<bool> {
        match self {
            Self::Counted {
                cycles: [ours, reference],
                ..
            } => Some(ours * WORK_OF[1] <= reference * WORK_OF[0]),
            Self::Unread(_) => None,
        }
    }

    /// This executor's median cycles over the reference's, to print.
    pub fn ratio(&self) -> Option<f64> {
        match self {
            Self::Counted {
                cycles: [ours, reference],
                ..
            } => Some(*ours as f64 / *reference as f64),
            Self::Unread(_) => None,
        }
    }

    /// The two medians, exact, in cycles a block: this executor's, then the reference's.
    pub fn medians(&self) -> Option<[String; 2]> {
        match self {
            Self::Counted { cycles, .. } => Some(cycles.map(halved)),
            Self::Unread(_) => None,
        }
    }

    /// What the judge prints of it: `of` is its process and `frame` its bar's name. The
    /// ratio is rounded to print; the verdict is the whole numbers'.
    pub fn said(&self, of: &str, frame: &str) -> String {
        match self {
            Self::Unread(why) => format!("{of}: {frame} unread: {why}"),
            Self::Counted {
                cycles: [ours, reference],
                core,
            } => {
                let verdict = if self.met() == Some(true) {
                    "met"
                } else {
                    "missed"
                };
                format!(
                    "{of}: {frame} {verdict}: {:.5} of the reference's cycles, {} against {} a block of {FRAMES} frames, held to core {core}",
                    *ours as f64 / *reference as f64,
                    halved(*ours),
                    halved(*reference)
                )
            }
        }
    }
}

/// A bar's verdict over a record's three processes, each met, missed (`Some(false)`) or
/// unread (`None`). One unread process is never met by the other two.
pub fn verdict(of: [Option<bool>; 3]) -> String {
    let states = [
        (Some(true), "met"),
        (Some(false), "missed"),
        (None, "unread"),
    ];
    let found = states.into_iter().filter_map(|(state, name)| {
        let nth = |at: usize| ["first", "second", "third"][at];
        let at: Vec<usize> = (0..3).filter(|at| of[*at] == state).collect();
        match at[..] {
            [] => None,
            [one] => Some((1, format!("{name} in the {}", nth(one)))),
            [_, _] => Some((2, format!("{name} in two processes of three"))),
            _ => Some((3, format!("{name} in each process"))),
        }
    });
    let mut found: Vec<(usize, String)> = found.collect();
    // The verdict of the most processes first; the order of the states among equals.
    found.sort_by_key(|(processes, _)| std::cmp::Reverse(*processes));
    let said: Vec<String> = found.into_iter().map(|(_, said)| said).collect();
    match &said[..] {
        [all] => all.clone(),
        [first, second] => format!("{first} and {second}"),
        _ => format!("{}, {} and {}", said[0], said[1], said[2]),
    }
}

/// A `held` row: the core its blocks were held to and whether either of its loads was over
/// the limit, or why the set was not read.
enum Held {
    Core { core: usize, loaded: bool },
    Unread(String),
}

/// A `counted` row: for each executor twice the median, the least and the most of its
/// blocks' cycles, with the blocks and the frames the row declares; or why there is no
/// count.
enum Counted {
    Of {
        cycles: [[u128; 3]; 2],
        blocks: usize,
        frames: u32,
    },
    None(String),
}

/// A held set's `# block` row, as far as the judge reads it.
struct Block {
    executor: usize,
    number: usize,
    /// The one core all its frames ended on, with the core unchanged from its start to its
    /// end, and those frames; `None` for a block that moved.
    on: Option<(usize, u32)>,
    /// The count, the nanoseconds the counter ran and the nanoseconds it was enabled.
    cycles: Option<[u64; 3]>,
}

/// What a `# cores` row carries of which core is the most capable.
enum Ranked {
    Capacity(Vec<Option<u32>>),
    /// The performance cores, then the others.
    Classes([Vec<usize>; 2]),
    /// The cores that are alike in greatest frequency, processor identity and cache sizes.
    Symmetric(Vec<usize>),
    /// The thread may run on one core.
    Single,
    None(String),
}

struct Cores {
    allowed: Result<Vec<usize>, String>,
    ranked: Ranked,
    /// The core the row says a held set is held to, or `None` for `-`.
    held: Option<usize>,
}

#[derive(Default)]
struct Set {
    /// The first row of this set that is malformed or repeats another.
    refused: Option<String>,
    held: Option<Held>,
    /// The free set's `counted` row, then the held set's.
    counted: [Option<Counted>; 2],
    blocks: Vec<Block>,
}

#[derive(Default)]
struct Process {
    refused: Option<String>,
    cores: Option<Cores>,
    /// What its `# counters` row says of the cycles counter: opened, or why not.
    counting: Option<Result<(), String>>,
    /// Whether its completion row has been read.
    complete: bool,
    /// The 2,000-draw frame's rows, then the steady frame's.
    sets: [Set; 2],
}

/// The frame bar's rows of a record's three processes.
#[derive(Default)]
pub struct Evidence {
    /// The first row that names none of the three processes.
    stray: Option<String>,
    processes: [Process; 3],
}

const MALFORMED: &str = "a row of the frame bar is not of its form";

fn malformed<T>() -> Result<T, String> {
    Err(MALFORMED.into())
}

/// A whole number a counter can hold.
fn count(cell: &str) -> Result<u64, String> {
    let digits = !cell.is_empty() && cell.bytes().all(|b| b.is_ascii_digit());
    let read = cell.parse().ok().filter(|_| digits);
    read.ok_or_else(|| format!("{cell:?} is no count a counter can hold"))
}

/// Whole numbers after a cell's name, or `None` for `-`.
fn counts<const N: usize>(cell: &str, named: &str) -> Result<Option<[u64; N]>, String> {
    let Some(of) = cell.strip_prefix(named).and_then(|c| c.strip_prefix(' ')) else {
        return malformed();
    };
    if of == "-" {
        return Ok(None);
    }
    let each = of.split(',').map(count).collect::<Result<Vec<_>, _>>()?;
    each.try_into().map(Some).or_else(|_| malformed())
}

/// Three numbers that are finite and not negative: a spread, or the three loads.
fn triple(cell: &str) -> Result<[f64; 3], String> {
    let each = cell.split(',').map(|n| n.parse::<f64>().ok());
    let each = each.collect::<Option<Vec<_>>>().unwrap_or_default();
    match each[..] {
        [a, b, c] if each.iter().all(|n| n.is_finite() && *n >= 0.) => Ok([a, b, c]),
        _ => malformed(),
    }
}

/// A list of cores as the reading prints it: `0-5,7`.
fn listed(ranges: &str) -> Result<Vec<usize>, String> {
    let mut all = vec![];
    for range in ranges.split(',') {
        let (from, to) = range.split_once('-').unwrap_or((range, range));
        match (from.parse::<usize>(), to.parse::<usize>()) {
            (Ok(from), Ok(to)) if from <= to && to < 4096 => all.extend(from..=to),
            _ => return malformed(),
        }
    }
    Ok(all)
}

/// An executor's cell of a `counted` row: its name, then the median, the least and the
/// most. The median is kept as its double.
fn spread(cell: &str, executor: &str) -> Result<[u128; 3], String> {
    let Some(of) = cell
        .strip_prefix(executor)
        .and_then(|c| c.strip_prefix(' '))
    else {
        return malformed();
    };
    let [median, least, most] = of.split(',').collect::<Vec<_>>()[..] else {
        return malformed();
    };
    let (whole, half) = match median.strip_suffix(".5") {
        Some(whole) => (whole, 1),
        None => (median, 0),
    };
    let twice = u128::from(count(whole)?) * 2 + half;
    Ok([twice, count(least)?.into(), count(most)?.into()])
}

/// A `# counters` row's cells: whether the cycles counter opened, or why it did not.
fn counters(cells: &[&str]) -> Result<Result<(), String>, String> {
    let [cycles, instructions, paranoid] = cells else {
        return malformed();
    };
    let opened = |cell: &str, named: &str| match cell
        .strip_prefix(named)
        .and_then(|c| c.strip_prefix(' '))
    {
        Some("opened") => Ok(Ok(())),
        Some(none) => match none.strip_prefix("none: ") {
            Some(why) => Ok(Err(why.to_owned())),
            None => malformed(),
        },
        None => malformed(),
    };
    // The instructions are beside the bar, and of the form all the same.
    let [cycles, _instructions] = [
        opened(cycles, "cycles")?,
        opened(instructions, "instructions")?,
    ];
    if !paranoid.starts_with("perf_event_paranoid ") {
        return malformed();
    }
    Ok(cycles)
}

fn cores(cells: &[&str]) -> Result<Cores, String> {
    let [allowed, evidence, held] = cells else {
        return malformed();
    };
    let (Some(allowed), Some(held)) = (
        allowed.strip_prefix("allowed "),
        held.strip_prefix("held to "),
    ) else {
        return malformed();
    };
    let held = match held {
        "-" => None,
        core => Some(count(core).or_else(|_| malformed())? as usize),
    };
    let allowed = match allowed.strip_prefix("none: ") {
        Some(why) => Err(why.to_owned()),
        None => Ok(listed(allowed)?),
    };
    let words: Vec<&str> = evidence.split(' ').collect();
    let ranked = match words[..] {
        ["capacity", each] => {
            let each = each.split(',').map(|c| match c {
                "-" => Ok(None),
                c => c.parse().map(Some).or_else(|_| malformed()),
            });
            Ranked::Capacity(each.collect::<Result<_, _>>()?)
        }
        ["classes", "core", performance, "atom", others] => {
            Ranked::Classes([listed(performance)?, listed(others)?])
        }
        // What was compared is stated: a frequency, an identity and the cache sizes.
        [
            "symmetric",
            "cpuinfo_max_freq",
            khz,
            "cpuinfo",
            identity,
            "cache",
            sizes,
            "on",
            on,
        ] if count(khz)? > 0 && identity != "-" && sizes != "-" => Ranked::Symmetric(listed(on)?),
        ["single"] => Ranked::Single,
        ["none:", ..] => Ranked::None(evidence["none: ".len().min(evidence.len())..].to_owned()),
        _ => return malformed(),
    };
    Ok(Cores {
        allowed,
        ranked,
        held,
    })
}

impl Cores {
    /// Whether the row establishes that `core`, which the held row names, is the most
    /// capable core the thread may run on, or why it does not.
    fn ranks(&self, core: usize) -> Result<(), String> {
        let allowed = self
            .allowed
            .as_ref()
            .map_err(|why| format!("the cores its thread may run on were not read: {why}"))?;
        // The row and the held row speak of one core.
        if self.held != Some(core) {
            let held = self.held.map_or("-".into(), |core| core.to_string());
            return Err(format!(
                "its cores row says held to {held}, where its held row names core {core}"
            ));
        }
        if !allowed.contains(&core) {
            return Err(format!(
                "held to core {core}, which its thread may not run on"
            ));
        }
        // A single allowed core needs no ranking.
        if allowed.len() == 1 {
            return Ok(());
        }
        match &self.ranked {
            Ranked::Capacity(each) => {
                let capacity = |core: usize| each.get(core).copied().flatten();
                let named = allowed.iter().filter_map(|&c| Some((capacity(c)?, c)));
                let Some((most, largest)) = named.max() else {
                    return Err(format!(
                        "no core its thread may run on names a capacity, so core {core} is not known to be the most capable"
                    ));
                };
                // A core that names no capacity beside one that does may be the larger.
                if let Some(unnamed) = allowed.iter().find(|&&c| capacity(c).is_none()) {
                    return Err(format!(
                        "core {unnamed} names no capacity where core {largest} names {most}, and may be the larger"
                    ));
                }
                match capacity(core) {
                    Some(held) if held == most => Ok(()),
                    held => Err(format!(
                        "held to core {core} of capacity {}, where core {largest} has {most}",
                        held.unwrap_or(0)
                    )),
                }
            }
            Ranked::Classes([performance, others]) => {
                let class = |c: &&usize| performance.contains(c) != others.contains(c);
                if let Some(neither) = allowed.iter().find(|c| !class(c)) {
                    return Err(format!(
                        "core {neither} is not of one of the two classes its cores row names"
                    ));
                }
                // The held core is of the performance list, whatever the thread may run on:
                // the other list may hold cores of more than one kind.
                if performance.contains(&core) {
                    return Ok(());
                }
                let unranked =
                    format!("held to core {core}, which is not of the performance class");
                Err(match allowed.iter().rfind(|c| performance.contains(c)) {
                    Some(larger) => format!("{unranked}, where core {larger} is"),
                    None => format!("{unranked}, and no core its thread may run on is"),
                })
            }
            Ranked::Symmetric(on) => match allowed.iter().find(|c| !on.contains(c)) {
                Some(other) => Err(format!(
                    "core {other} is not among the cores its cores row says are alike"
                )),
                None => Ok(()),
            },
            Ranked::Single => Err(format!(
                "its cores row says its thread may run on one core, where it may run on {}",
                allowed.len()
            )),
            Ranked::None(why) => Err(format!(
                "nothing ranks the cores its thread may run on: {why}"
            )),
        }
    }
}

impl Set {
    fn held_row(&mut self, cells: &[&str]) -> Result<(), String> {
        let held = match *cells {
            [why] => match why.strip_prefix("not read: ") {
                Some(why) => Held::Unread(why.to_owned()),
                None => return malformed(),
            },
            [before, after, ratio, v, vw, vo, w, ww, wo, core] => {
                let loaded = triple(before)?[0] > MAX_LOAD || triple(after)?[0] > MAX_LOAD;
                for spread in [ratio, v, vw, vo, w, ww, wo] {
                    let [median, least, most] = triple(spread)?;
                    if !(least <= median && median <= most) {
                        return malformed();
                    }
                }
                let core = core.strip_prefix("core ").and_then(|c| c.parse().ok());
                let Some(core) = core else {
                    return malformed();
                };
                Held::Core { core, loaded }
            }
            _ => return malformed(),
        };
        match self.held.replace(held) {
            None => Ok(()),
            Some(_) => Err("a second held row for one set".into()),
        }
    }

    fn counted_row(&mut self, cells: &[&str]) -> Result<(), String> {
        let (set, counted) = match *cells {
            [set, why] => match why.strip_prefix("none: ") {
                Some(why) => (set, Counted::None(why.to_owned())),
                None => return malformed(),
            },
            [set, ours, reference, blocks, frames] => {
                let cycles = [
                    spread(ours, EXECUTORS[0])?,
                    spread(reference, EXECUTORS[1])?,
                ];
                let [Some([blocks]), Some([frames])] =
                    [counts::<1>(blocks, "blocks")?, counts(frames, "frames")?]
                else {
                    return malformed();
                };
                let (blocks, frames) = (blocks as usize, frames.min(u32::MAX.into()) as u32);
                (
                    set,
                    Counted::Of {
                        cycles,
                        blocks,
                        frames,
                    },
                )
            }
            _ => return malformed(),
        };
        let set = match set {
            "free" => 0,
            "held" => 1,
            _ => return malformed(),
        };
        match self.counted[set].replace(counted) {
            None => Ok(()),
            Some(_) => Err("a second counted row for one set".into()),
        }
    }

    fn block_row(&mut self, cells: &[&str]) -> Result<(), String> {
        let [set, executor, number, readings @ ..] = cells else {
            return malformed();
        };
        match *set {
            // The free set's blocks are beside the bar.
            "free" => return Ok(()),
            "held" => {}
            _ => return malformed(),
        }
        let Some(executor) = EXECUTORS.iter().position(|name| name == executor) else {
            return Err(format!(
                "a block row names an executor that is neither {} nor {}",
                EXECUTORS[0], EXECUTORS[1]
            ));
        };
        let Ok(number) = number.parse::<usize>() else {
            return malformed();
        };
        let [
            _cpu,
            _wall,
            _off,
            _busy,
            _drained,
            from,
            to,
            cores,
            changes,
            _capacity,
            _voluntary,
            _involuntary,
            _mhz,
            _before,
            _after,
            _estimate,
            cycles,
            instructions,
            threads,
            process,
            thread,
        ] = readings
        else {
            return Err(format!(
                "a block row holds {} readings where its form holds 21",
                readings.len()
            ));
        };
        // Beside the bar, and of the form all the same.
        counts::<3>(instructions, "instructions")?;
        counts::<2>(threads, "threads")?;
        counts::<2>(process, "process")?;
        counts::<2>(thread, "thread")?;
        let on = cores.split_once(':').and_then(|(core, frames)| {
            let stayed = from == to && *from == core && *changes == "0";
            stayed.then_some((core.parse().ok()?, frames.parse().ok()?))
        });
        self.blocks.push(Block {
            executor,
            number,
            on,
            cycles: counts(cycles, "cycles")?,
        });
        Ok(())
    }

    /// Twice each executor's median cycles a block, where the held set's `counted` row is
    /// what its `# block` rows give, each block whole on `core`; or why it is not.
    fn joined(
        &self,
        core: usize,
        cycles: &[[u128; 3]; 2],
        (blocks, frames): (usize, u32),
    ) -> Result<[u128; 2], String> {
        if (blocks, frames) != (BLOCKS, FRAMES) {
            return Err(format!(
                "its counted row is of {blocks} blocks of {frames} frames, where a set holds {BLOCKS} of {FRAMES}"
            ));
        }
        let mut medians = [0; 2];
        for (executor, name) in EXECUTORS.iter().enumerate() {
            let of = self.blocks.iter().filter(|b| b.executor == executor);
            let mut of: Vec<&Block> = of.collect();
            if of.len() != BLOCKS {
                return Err(format!(
                    "{} block rows of {name} where a set holds {BLOCKS}",
                    of.len()
                ));
            }
            of.sort_by_key(|block| block.number);
            if of.iter().map(|b| b.number).ne(1..=BLOCKS) {
                return Err(format!(
                    "the block rows of {name} are not numbered 1 to {BLOCKS}"
                ));
            }
            let mut counts = vec![];
            for block in of {
                let n = block.number;
                if block.on != Some((core, FRAMES)) {
                    return Err(format!(
                        "block {n} of {name} was not {FRAMES} frames on core {core}, the core its held row names"
                    ));
                }
                let Some([count, ran, enabled]) = block.cycles else {
                    return Err(format!("block {n} of {name} holds no count of its cycles"));
                };
                // Complete by the whole numbers, before anything is rounded.
                if ran == 0 || ran != enabled {
                    return Err(format!(
                        "the cycles counter ran {ran} ns of the {enabled} it was enabled in block {n} of {name}"
                    ));
                }
                if count == 0 {
                    return Err(format!("block {n} of {name} counted no cycle"));
                }
                counts.push(count);
            }
            counts.sort_unstable();
            let twice = u128::from(counts[BLOCKS / 2]) + u128::from(counts[(BLOCKS - 1) / 2]);
            let given = [twice, counts[0].into(), counts[BLOCKS - 1].into()];
            if cycles[executor] != given {
                return Err(format!(
                    "its counted row gives {name} other cycles than its block rows"
                ));
            }
            medians[executor] = twice;
        }
        Ok(medians)
    }
}

/// The kinds of row the bar rests on, by their first cell.
const KINDS: [&str; 6] = [
    "# cores",
    "# counters",
    "# complete",
    "# block",
    "held",
    "counted",
];

impl Evidence {
    /// Reads a row of the frame bar's kinds, or returns false for a row of another kind.
    /// The kind is known by the row's first word or two, before its cells are looked for.
    /// A row that is not of its form, whose cells are not tab-separated from its first
    /// character on, that repeats another or that follows its process's completion row
    /// leaves what it is of unread: its set where it names one, its process where it
    /// names that alone, and every process where it names none.
    pub fn row(&mut self, line: &str) -> bool {
        // The kind is known whatever is before it or between its cells.
        let said = line.trim_start();
        let of = |kind: &&&str| {
            let rest = said.strip_prefix(**kind);
            rest.is_some_and(|rest| rest.is_empty() || rest.starts_with(['\t', ' ']))
        };
        let Some(&kind) = KINDS.iter().find(of) else {
            return false;
        };
        let cells: Vec<&str> = line.split('\t').collect();
        // The words after the kind name the process and the workload.
        let tabbed = cells[0] == kind;
        let named: Vec<&str> = match tabbed {
            true => cells[1..].to_vec(),
            false => said[kind.len()..].split_whitespace().collect(),
        };
        let head = match tabbed {
            true => cells[..cells.len().min(6)].join(" "),
            false => {
                let words: Vec<&str> = line.split_whitespace().take(7).collect();
                words.join(" ")
            }
        };
        let refuse = |slot: &mut Option<String>, why: String| {
            slot.get_or_insert(format!("{why}: {head}"));
        };
        let process = named.first().and_then(|p| p.parse::<usize>().ok());
        let Some(process) = process.filter(|p| (1..=3).contains(p)) else {
            refuse(
                &mut self.stray,
                "a row names none of the three processes".into(),
            );
            return true;
        };
        let process = &mut self.processes[process - 1];
        let read = if !tabbed {
            malformed()
        } else if process.complete {
            Err("a row follows its process's completion row".into())
        } else {
            Ok(())
        };
        if matches!(kind, "# cores" | "# counters" | "# complete") {
            let read = read.and_then(|()| match kind {
                "# cores" => {
                    let read = cores(&cells[2..])?;
                    match process.cores.replace(read) {
                        None => Ok(()),
                        Some(_) => Err("a second cores row".into()),
                    }
                }
                "# counters" => {
                    let read = counters(&cells[2..])?;
                    match process.counting.replace(read) {
                        None => Ok(()),
                        Some(_) => Err("a second counters row".into()),
                    }
                }
                _ if cells.len() != 2 => malformed(),
                _ => {
                    process.complete = true;
                    Ok(())
                }
            });
            if let Err(why) = read {
                refuse(&mut process.refused, why);
            }
            return true;
        }
        let set = match named.get(1) {
            Some(&"heavy") => &mut process.sets[0],
            Some(&"steady") => &mut process.sets[1],
            _ => {
                refuse(&mut process.refused, "a row names neither workload".into());
                return true;
            }
        };
        let read = read.and_then(|()| match kind {
            "held" => set.held_row(&cells[3..]),
            "counted" => set.counted_row(&cells[3..]),
            _ => set.block_row(&cells[3..]),
        });
        if let Err(why) = read {
            refuse(&mut set.refused, why);
        }
        true
    }

    /// What the frame bar finds of one workload of one process: its held set's count,
    /// where the record establishes the set, the count and that its core is the most
    /// capable. The reasons it is unread, in the order they are looked for: a row that
    /// names no process; a row of the process or the set that is not of its form, repeats
    /// another or follows the completion row; no held set; a held set that was not read,
    /// or was taken over the load limit; no count; a count that is none; no counters row,
    /// or one that says the cycles counter did not open; a count its block rows do not
    /// give; no cores row, one whose allowed cores were not read, or one that names
    /// another core than the held row's; a core the cores row does not establish as the
    /// most capable; and no completion row.
    pub fn work(&self, process: usize, workload: usize) -> Work {
        let found = || -> Result<Work, String> {
            let of = &self.processes[process];
            let set = &of.sets[workload];
            if let Some(why) = self.stray.as_ref().or(of.refused.as_ref()) {
                return Err(why.clone());
            }
            if let Some(why) = &set.refused {
                return Err(why.clone());
            }
            let core = match &set.held {
                None => return Err("the record holds no held set".into()),
                Some(Held::Unread(why)) => return Err(format!("the held set was not read: {why}")),
                Some(Held::Core { loaded: true, .. }) => {
                    return Err(format!(
                        "the held set was taken over a one-minute load of {MAX_LOAD}"
                    ));
                }
                Some(Held::Core { core, .. }) => *core,
            };
            let cycles = match &set.counted[1] {
                None => return Err("the record holds no count of the held set".into()),
                Some(Counted::None(why)) => {
                    return Err(format!("the thread's cycles were not counted: {why}"));
                }
                Some(Counted::Of {
                    cycles,
                    blocks,
                    frames,
                }) => {
                    // A count stands only beside a counter the process says it opened.
                    match &of.counting {
                        None => {
                            return Err(
                                "no counters row says that its cycles counter opened".into()
                            );
                        }
                        Some(Err(why)) => {
                            return Err(format!(
                                "its counters row says the cycles counter did not open ({why}), beside a count of its held set"
                            ));
                        }
                        Some(Ok(())) => set.joined(core, cycles, (*blocks, *frames))?,
                    }
                }
            };
            let Some(cores) = &of.cores else {
                return Err(format!(
                    "no cores row says that core {core} is the most capable"
                ));
            };
            cores.ranks(core)?;
            if !of.complete {
                return Err(
                    "its process printed no completion row, which ends the rows of a process that finished"
                        .into(),
                );
            }
            Ok(Work::Counted { cycles, core })
        };
        found().unwrap_or_else(Work::Unread)
    }
}

#[cfg(test)]
#[path = "frame_bar_tests.rs"]
pub mod tests;
