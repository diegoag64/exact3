//! A merge published in slices (LLP 1172.026.004.002.000 §3, the layout's second slice).
//!
//! A merge between levels writes at most a slice's bytes a maintenance call, then
//! publishes a layout that is whole. Its output grows in the table of its oldest input:
//! that table lists the output's parts up to the last key the output holds, then the
//! oldest input's own parts above it; every newer input loses the range the output holds.
//! A part that straddles that key is listed again with its interval narrowed to the rows
//! above it, unwritten, and reads keep to a part's listed interval. So no run is added, and
//! each key is listed in each run at most once: a key the output holds is in the oldest
//! input's table alone, and a key above it is where it was. The next call goes on from that
//! key; a reopened store goes on from its layout, where the done part of the output meets
//! nothing and moves.
//!
//! While a merge is in progress the level rules choose no other merge. A flush lists a run
//! of its own ahead of it where the list has room, and otherwise waits for the merge to end.
//! A slice is charged to pacing as it is written.
use super::super::parts::table::Table;
use super::super::parts::Part;
use super::read::{PageIo, PartRow, RowsOfPart};
use super::walk::{Walk, Written};
use super::write::Appends;
use super::{Frozen, Parts, Run};
use crate::maintenance::Job;
use exact_store_api::Refusal;
use exact_store_files::FileLayer;
use std::collections::BTreeSet;
use std::ops::Bound;
use std::rc::Rc;

/// A merge in progress: its inputs' places in the list, the last key its output holds,
/// the parts it narrowed, which it rewrites rather than moves, and the families keeping a
/// small part in its output.
#[derive(Clone)]
pub(crate) struct Merging {
    /// Whether the merge is a flush, whose frozen log is retired at its end.
    frozen: bool,
    pub(crate) from: usize,
    pub(crate) to: usize,
    pub(super) after: Vec<u8>,
    narrowed: Vec<(u32, u64)>,
    kept: Vec<usize>,
}

pub(crate) struct Ending {
    pub(crate) written: Written,
    pub(crate) tails: Vec<Option<Part>>,
    reader: Option<RowsOfPart>,
}

impl Ending {
    pub(crate) fn new(written: Written) -> Self {
        Self {
            written,
            tails: Vec::new(),
            reader: None,
        }
    }
}

fn straddling<'a>(list: &'a [Part], boundary: &[u8]) -> Option<&'a Part> {
    let at = list.partition_point(|p| p.first.as_slice() <= boundary);
    at.checked_sub(1)
        .and_then(|i| list.get(i))
        .filter(|p| p.last.as_slice() > boundary)
}

impl Parts {
    /// The bytes after which a slice stops at a part's end: three quarters of its bound,
    /// a quarter of a run file's seal, so the parts it releases last and its table pages
    /// stay within the bound.
    pub(crate) fn stop(&self) -> u64 {
        #[cfg(any(test, feature = "observe"))]
        if self.seed == super::Seed::PublishAtEnd {
            return u64::MAX;
        }
        #[cfg(any(test, feature = "observe"))]
        if self.slice != 0 {
            return self.slice;
        }
        self.seal / 16 * 3
    }

    /// Where a slice of the merge `job` begins: the merge it goes on with, the first part
    /// of each input above what the output holds, the first of the frozen log's keys above
    /// it, and its walk. The log's keys state no commit in its parts, as a merge's do, since
    /// the runs' commit is the root's until the flush ends.
    pub(crate) fn merge_begin(
        &mut self,
        lists: &[Rc<Vec<Part>>],
        job: Job,
        frozen: Option<&Frozen<'_>>,
    ) -> (Option<Merging>, Vec<usize>, usize, Walk) {
        let resume = self.merging.take();
        let resume = resume.filter(|m| (m.frozen, m.from, m.to) == (job.frozen, job.from, job.to));
        let after = resume.as_ref().map(|m| m.after.as_slice());
        let log = frozen.map_or(0, |f| {
            after.map_or(0, |b| f.0.partition_point(|row| row.0 <= b))
        });
        let full = &lists[job.from..job.to];
        let starts: Vec<usize> = full
            .iter()
            .map(|list| after.map_or(0, |b| list.partition_point(|p| p.first.as_slice() <= b)))
            .collect();
        let walk = Walk {
            stop: self.stop(),
            after: after.map(<[u8]>::to_vec),
            kept: resume.as_ref().map_or_else(Vec::new, |m| m.kept.clone()),
            fixed: resume
                .as_ref()
                .map_or_else(Vec::new, |m| m.narrowed.clone()),
            to: job.to,
            last: 0,
        };
        (resume, starts, log, walk)
    }

    /// Ends a slice of the merge `job` whose walk wrote `written` from the inputs in `lists`
    /// beginning at `starts`: its tables written and its list in place. Answers whether it
    /// began the merge.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn merge_end<F: FileLayer + super::RunFiles>(
        &mut self,
        files: &mut F,
        lists: &[Rc<Vec<Part>>],
        job: Job,
        starts: &[usize],
        resume: Option<Merging>,
        ending: Ending,
        out: &mut Appends,
    ) -> Result<bool, Refusal> {
        let Ending { written, tails, .. } = ending;
        let full = &lists[job.from..job.to];
        let inputs: Vec<&[Part]> = full.iter().zip(starts).map(|(l, &s)| &l[s..]).collect();
        self.account(&written.changes, written.stopped.as_deref())?;
        self.count_short(&written.output);
        let stopped = written.stopped.as_deref();
        let output: BTreeSet<(u32, u64)> =
            written.output.iter().map(|p| (p.file, p.offset)).collect();
        let (mut runs, mut narrowed, mut gone) = (Vec::new(), Vec::new(), Vec::new());
        let oldest = inputs.len() - 1;
        for (k, list) in inputs.iter().enumerate() {
            let taken = stopped.map_or(list.len(), |b| {
                list.partition_point(|p| p.first.as_slice() <= b)
            });
            #[cfg(any(test, feature = "observe"))]
            let whole = stopped
                .filter(|_| self.seed == super::Seed::Unnarrowed)
                .and_then(|boundary| straddling(list, boundary));
            #[cfg(not(any(test, feature = "observe")))]
            let whole: Option<&Part> = None;
            let rest = tails.get(k).and_then(Option::as_ref);
            let taken_places: BTreeSet<(u32, u64)> =
                list[..taken].iter().map(|p| (p.file, p.offset)).collect();
            let mut remove = Vec::new();
            for part in list[..taken].iter().filter(|p| Some(*p) != whole) {
                let place = (part.file, part.offset);
                if k == oldest && output.contains(&place) {
                    continue;
                }
                remove.push(part.first.clone());
                if rest.as_ref().is_none_or(|r| (r.file, r.offset) != place)
                    && !output.contains(&place)
                {
                    gone.push(place);
                }
            }
            let mut insert: Vec<Part> = Vec::new();
            let mut parts: Vec<Part> = full[k][..starts[k]].to_vec();
            if k == oldest {
                let moved = |p: &&Part| taken_places.contains(&(p.file, p.offset));
                insert.extend(written.output.iter().filter(|p| !moved(p)).cloned());
                parts.extend(written.output.iter().cloned());
            }
            if let Some(rest) = rest {
                #[cfg(any(test, feature = "observe"))]
                {
                    let mut counts = self.counts.get();
                    counts.narrowed += 1;
                    self.counts.set(counts);
                }
                narrowed.push((rest.file, rest.offset));
                insert.push(rest.clone());
                parts.push(rest.clone());
            }
            parts.extend(list[taken..].iter().cloned());
            if let Some(whole) = whole {
                let at = parts.partition_point(|p| p.first < whole.first);
                parts.insert(at, whole.clone());
            }
            let io = PageIo {
                parts: self,
                files,
                out: Some(out),
            };
            let root = self.list[job.from + k].root;
            let root = Table::new(io).rewrite(Some(root), &remove, &insert)?;
            runs.push(match root {
                Some(root) => Some(self.run_of(files, root, parts)?),
                None => None,
            });
        }
        let runs: Vec<Run> = runs.into_iter().flatten().collect();
        let to = job.from + runs.len();
        drop(self.list.splice(job.from..job.to, runs));
        self.forget(&gone);
        self.merging = match written.stopped {
            Some(after) if to > job.from => Some(Merging {
                frozen: job.frozen,
                from: job.from,
                to,
                after,
                narrowed,
                kept: written.kept,
            }),
            _ => None,
        };
        Ok(resume.is_none())
    }

    /// Reads the tails of inputs that straddle the output boundary before changing the
    /// layout. The reader and the completed tails stay with this merge across calls.
    pub(crate) fn read_tails<F: FileLayer + super::RunFiles>(
        &self,
        files: &mut F,
        lists: &[Rc<Vec<Part>>],
        starts: &[usize],
        ending: &mut Ending,
    ) -> Result<bool, Refusal> {
        let Some(boundary) = ending.written.stopped.as_deref() else {
            return Ok(true);
        };
        #[cfg(any(test, feature = "observe"))]
        if self.seed == super::Seed::Unnarrowed {
            return Ok(true);
        }
        for (list, &start) in lists.iter().zip(starts).skip(ending.tails.len()) {
            let tail = match straddling(&list[start..], boundary) {
                Some(part) => {
                    let reader = ending
                        .reader
                        .get_or_insert_with(|| RowsOfPart::new(part, super::walk::READ_WINDOW));
                    let Some(rows) = reader.read(self, files, Bound::Excluded(boundary))? else {
                        return Ok(false);
                    };
                    ending.reader = None;
                    self.narrow(part, rows)?
                }
                None => None,
            };
            ending.tails.push(tail);
        }
        Ok(true)
    }

    /// A part's listed tail and the sums of its remaining rows.
    fn narrow(&self, part: &Part, rows: Vec<PartRow>) -> Result<Option<Part>, Refusal> {
        let mut rest = Part {
            file: part.file,
            offset: part.offset,
            length: part.length,
            checksum: part.checksum,
            ..Part::default()
        };
        let (mut run, mut put) = (0, false);
        let mut summary = Vec::new();
        for (key, value, _, pointed) in rows {
            if rest.rows == 0 {
                rest.first = key.to_vec();
            }
            rest.last.clear();
            rest.last.extend_from_slice(&key);
            rest.rows += 1;
            if value.is_none() {
                rest.deletes += 1;
                run += 1;
                rest.stretch = rest.stretch.max(run);
                if !put {
                    rest.leading_deletes = run;
                }
            } else {
                (run, put) = (0, true);
            }
            if pointed {
                let pointer = super::values::Pointer::decode(value.as_deref().unwrap_or_default())?;
                rest.values += u64::from(pointer.length);
                rest.named |= pointer.bit();
                summary.push((pointer.file, pointer.length));
            }
        }
        rest.trailing_deletes = run;
        self.save_summary(&rest, summary);
        Ok((rest.rows > 0).then_some(rest))
    }

    /// The merge in progress, as the level rules continue it.
    pub(crate) fn merging(&self) -> Option<Job> {
        self.merging.as_ref().map(|m| Job {
            frozen: m.frozen,
            from: m.from,
            to: m.to,
        })
    }
}
