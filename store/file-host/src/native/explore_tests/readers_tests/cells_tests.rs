//! The readers instrument's cells of coverage. A cell is the kind of call a first cut fell
//! in (a reply, an open, a close, or a maintenance call by the work it selected) and the
//! kind of file operation cut; for a second cut, also the phase of the recovering leg the
//! operation belongs to (its open, a slice outside a job, or its first job by step) and that
//! operation's kind. Each history's cells are listed in `cells.txt`, one line each, with
//! the fewest times the run must judge an image of the cell, or an excuse; a cell the run
//! meets that the list lacks fails by name, as does a listed cell under its floor.
use super::super::*;
use std::fmt::Write as _;

/// What the store says of its maintenance: the work the last call selected, then what
/// retirement, the witnesses and the log's fills have done so far.
#[cfg(feature = "observe")]
pub type Service = (
    exact_store_web::native::runs::Maintenance,
    crate::Retired,
    [u64; 4],
    u64,
);
#[cfg(not(feature = "observe"))]
pub type Service = ();

#[cfg(feature = "observe")]
pub fn service(h: &Handle) -> Service {
    let (step, retired, witnesses) = h.service_work();
    (step, retired, witnesses, h.witnesses().fills)
}
#[cfg(not(feature = "observe"))]
pub fn service(_: &Handle) -> Service {}

/// The kind of one maintenance call, from the service before and after it.
#[cfg(feature = "observe")]
pub fn kind(before: &Service, after: &Service) -> String {
    use exact_store_web::native::runs::{Job, JobStep, Maintenance as M};
    let job = |j: Job| match j {
        Job::Flush => "flush",
        Job::Merge => "merge",
        Job::PartCleaning => "part cleaning",
        Job::ValueRelocation => "value relocation",
    };
    let step = |s: JobStep| match s {
        JobStep::Append => "append",
        JobStep::Sync => "sync",
        JobStep::Root => "root",
    };
    // A fill selects no work of the store's: it is known by the fills it adds.
    if after.3 > before.3 {
        return "fill".into();
    }
    match after.0 {
        M::Job(j, s) => format!("{} {}", job(j), step(s)),
        M::Prepare(j) => format!("{} preparation", job(j)),
        M::TailCount => "tail count".into(),
        M::Freeze => "freeze".into(),
        M::Staging => "staging".into(),
        M::Idle if after.1.unlinked > before.1.unlinked => "retirement".into(),
        M::Idle if after.2 != before.2 => "floor".into(),
        M::Idle => "idle".into(),
        M::None => "other".into(),
    }
}
/// Without the store's account of its work every call is one kind, which no list names.
#[cfg(not(feature = "observe"))]
pub fn kind(_: &Service, _: &Service) -> String {
    "maintenance (observe off)".into()
}

const JOBS: [&str; 4] = ["flush ", "merge ", "part cleaning ", "value relocation "];

/// Whether a call of `kind` is a step of a job.
pub fn in_job(kind: &str) -> bool {
    JOBS.iter().any(|j| kind.starts_with(j))
}
/// Whether a call of `kind` ends its job: its root, or a preparation that held nothing.
pub fn ends_job(kind: &str) -> bool {
    in_job(kind) && (kind.ends_with(" root") || kind.ends_with(" preparation"))
}

/// What a run spent on one cell.
#[derive(Clone, Default, Debug)]
pub struct Cell {
    /// Images judged in the cell, a cached reading among them.
    pub judged: usize,
    /// Writer legs run for the cell: fresh images' and their mutants'.
    pub legs: usize,
    /// Distinct places in the history: a first cut's call and operation, and for a second
    /// cut also the leg's operation.
    pub places: BTreeSet<(usize, usize, usize)>,
    /// Legs of first-cut images that hold the cell's recovering operation, cut or not.
    pub held: usize,
}

/// Every cell a run met.
#[derive(Default, Debug)]
pub struct Cells(pub BTreeMap<String, Cell>);

impl Cells {
    pub fn get(&mut self, cell: &str) -> &mut Cell {
        if !self.0.contains_key(cell) {
            self.0.insert(cell.to_owned(), Cell::default());
        }
        self.0.get_mut(cell).unwrap()
    }
    pub fn judged(&self, cell: &str) -> usize {
        self.0.get(cell).map_or(0, |c| c.judged)
    }

    /// The table: each cell's images judged, legs, places and legs holding it.
    pub fn table(&self) -> String {
        let mut out = String::from("  judged | legs | places | held by | cell\n");
        for (name, c) in &self.0 {
            let (j, l, p, h) = (c.judged, c.legs, c.places.len(), c.held);
            let _ = writeln!(out, "  {j} | {l} | {p} | {h} | {name}");
        }
        out
    }
}

/// A first cut's cell.
pub fn first(call: &str, class: &str) -> String {
    format!("first | {call} | {class}")
}
/// A second cut's cell: the first cut's call and operation, the leg's phase and operation.
pub fn second(call: &str, class: &str, phase: &str, op: &str) -> String {
    format!("second | {call} | {class} | {phase} | {op}")
}

/// The phase of a second cut inside the leg's first job.
pub const FIRST_JOB: &str = " | first job | ";

/// The phase of the leg's operation `i`: its open, a slice outside a job, or its first job.
pub fn phase(slices: &[(usize, String)], opened: usize, i: usize) -> &'static str {
    if i < opened {
        return "open";
    }
    let kind = slices.iter().find(|(end, _)| i < *end).map_or("", |s| &s.1);
    match in_job(kind) {
        true => "first job",
        false => "slice",
    }
}

/// One line of the list: a cell of a history, and its floor or the excuse for none.
pub struct Listed {
    pub history: String,
    pub cell: String,
    pub floor: Option<usize>,
}

/// The list's lines: `history | cell | floor` or `history | cell | excused: why`, a
/// cell's own fields separated as `first` and `second` write them.
pub fn list(text: &str) -> Vec<Listed> {
    let line = |l: &str| {
        let fields: Vec<&str> = l.split(" | ").collect();
        assert!(fields.len() >= 4, "a list line has too few fields: {l}");
        let last = fields[fields.len() - 1];
        let floor = match last.strip_prefix("excused: ") {
            Some(why) => {
                assert!(!why.trim().is_empty(), "an excuse gives its reason: {l}");
                None
            }
            None => Some(last.parse().unwrap_or_else(|_| panic!("no floor: {l}"))),
        };
        Listed {
            history: fields[0].to_owned(),
            cell: fields[1..fields.len() - 1].join(" | "),
            floor,
        }
    };
    let lines = text
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'));
    lines.map(line).collect()
}

/// A cell's floor: it is judged this many times, or every time it is met if fewer.
pub const FLOOR: usize = 4;

/// Every way `cells`, met by a run of `history`, falls short of `list`: a listed cell
/// judged fewer times than its floor, and a cell met (judged, or held by a leg) that is
/// not listed, with the line that lists it.
pub fn short(history: &str, cells: &Cells, list: &[Listed]) -> Vec<String> {
    let mine: Vec<&Listed> = list.iter().filter(|l| l.history == history).collect();
    let mut out = Vec::new();
    for l in &mine {
        let judged = cells.judged(&l.cell);
        if let Some(floor) = l.floor.filter(|&f| judged < f) {
            out.push(format!(
                "{history}: cell \"{}\" judged {judged} times, under its floor {floor}",
                l.cell
            ));
        }
    }
    for (name, c) in &cells.0 {
        let met = c.judged > 0 || c.held > 0;
        if met && !mine.iter().any(|l| l.cell == *name) {
            let floor = c.judged.min(FLOOR);
            out.push(format!(
                "{history}: cell \"{name}\" is not listed; list it as \"{history} | {name} | \
                 {floor}\", or excuse it"
            ));
        }
    }
    out
}
