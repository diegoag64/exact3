use crate::*;
use std::collections::{BTreeMap, BTreeSet};

pub fn generated(seed: u64, count: u16) -> Vec<Step> {
    let mut rng = Random(seed);
    let refusal = (count >= 4).then(|| count - 3);
    (0..count)
        .map(|index| {
            // A single put with a one-byte key contributes 39 bytes before the value.
            if count >= 2 && !matches!(refusal, Some(0 | 1)) {
                match index {
                    0 => {
                        let len =
                            [510, UNIT - 2, 514, UNIT + 2, UNIT, 3 * UNIT][(seed % 6) as usize];
                        let edits = vec![Edit::Put(vec![8], vec![7; len - 39])];
                        return Step::Commit(Durability::Relaxed, edits);
                    }
                    1 => {
                        return Step::Commit(Durability::Strict, vec![Edit::Put(vec![9], vec![9])])
                    }
                    _ => {}
                }
            }
            let durability = if rng.below(3) == 0 {
                Durability::Strict
            } else {
                Durability::Relaxed
            };
            let edits = (0..rng.below(4))
                .map(|_| {
                    let key = vec![rng.below(8) as u8];
                    if rng.below(4) == 0 {
                        Edit::Delete(key)
                    } else {
                        Edit::Put(key, vec![rng.below(256) as u8])
                    }
                })
                .collect();
            if refusal == Some(index) {
                let call = if seed.is_multiple_of(2) {
                    Call::Write
                } else {
                    Call::Flush
                };
                Step::Refuse(call, Durability::Strict, edits)
            } else {
                Step::Commit(durability, edits)
            }
        })
        .collect()
}

#[allow(
    clippy::result_large_err,
    reason = "The public finding carries its replay line and report inline."
)]
pub fn explore<S: Subject>(seed: u64, script: &[Step], limits: Limits) -> Result<Report, Finding> {
    let (mut checkpoint, mut checked) = (None, BTreeSet::new());
    drive::<S>(seed, script, |point, crash, oracle, report| {
        let point_seed = point
            .bytes()
            .fold(seed, |n, b| n.rotate_left(7) ^ u64::from(b));
        let mut images = |crash: &Crash, branch: &str| {
            let seed = branch
                .bytes()
                .fold(point_seed, |n, b| n.rotate_left(7) ^ u64::from(b));
            let states = crash.states(seed, limits.exhaustive, limits.samples);
            let coverage = if branch.is_empty() {
                &mut report.script
            } else {
                &mut report.recovery
            };
            let class = if states.exhaustive {
                &mut coverage.exhaustive
            } else {
                &mut coverage.sampled
            };
            class.0 += 1;
            class.1 += states.images.len();
            states.images
        };
        let prefix = (
            oracle.epoch,
            oracle.prefixes.len(),
            *oracle.flushed.last().unwrap(),
        );
        if checkpoint.replace(prefix) != Some(prefix) {
            checked.clear();
        }
        for (image, choices) in images(&crash, "") {
            if oracle.corrupt.is_none() && !checked.insert(image.clone()) {
                continue;
            }
            if let Err((rule, suffix)) = oracle.check::<S>(image, &mut images) {
                let path = format!("{choices}{suffix}");
                return Err(finding(seed, point, &path, rule, *report));
            }
        }
        Ok(())
    })
}

/// Rebuilds the crash from a counterexample and the original script.
#[allow(
    clippy::result_large_err,
    reason = "The replay visitor returns the explorer's finding without another allocation."
)]
pub fn replay<S: Subject>(script: &[Step], line: &str) -> Option<Finding> {
    let mut fields = line.split_ascii_whitespace();
    let seed = fields.next()?.strip_prefix("seed=")?.parse().ok()?;
    let site = fields.next()?.strip_prefix("point=")?;
    let choices = fields.next()?.strip_prefix("choices=")?;
    let (outer, inner) = choices.split_once(';').unwrap_or((choices, ""));
    drive::<S>(seed, script, |point, crash, oracle, report| {
        if point != site {
            return Ok(());
        }
        let Some(image) = crash.resolve(outer) else {
            return Ok(());
        };
        oracle
            .check::<S>(image, &mut |crash, branch| {
                let selected = || {
                    let path = inner
                        .strip_prefix(branch)?
                        .strip_prefix(';')?
                        .split(';')
                        .next()?;
                    Some((crash.resolve(path)?, path.to_owned()))
                };
                selected().into_iter().collect()
            })
            .map_err(|(rule, suffix)| {
                finding(seed, point, &format!("{outer}{suffix}"), rule, *report)
            })
    })
    .err()
    .filter(|failure| failure.line == line)
}

type Images = BTreeMap<Image, String>;

struct Oracle {
    epoch: u64,
    prefixes: Vec<Rows>,
    flushed: Vec<usize>,
    corrupt: Option<(usize, Proof)>,
}

enum Proof {
    Fixed(bool),
    Record(FileNumber, usize, Vec<u8>),
}

impl Oracle {
    fn include(&mut self, edits: &[Edit]) {
        let mut rows: BTreeMap<_, _> = self.prefixes.last().unwrap().iter().cloned().collect();
        for edit in edits {
            match edit {
                Edit::Put(key, value) => {
                    rows.insert(key.clone(), value.clone());
                }
                Edit::Delete(key) => {
                    rows.remove(key);
                }
            }
        }
        self.prefixes.push(rows.into_iter().collect());
    }

    fn check<S: Subject>(
        &self,
        image: Image,
        images: &mut impl FnMut(&Crash, &str) -> Images,
    ) -> Result<(), (Rule, String)> {
        let fail = |rule| (rule, String::new());
        let files = Files::from_image(image.clone());
        files.take_trace(false);
        let epoch = self.epoch.saturating_add(1);
        let must_refuse = self.corrupt.as_ref().is_some_and(|(_, proof)| match proof {
            Proof::Fixed(required) => *required,
            Proof::Record(file, at, bytes) => {
                image
                    .get(file)
                    .and_then(|data| data.get(*at..*at + bytes.len()))
                    == Some(bytes.as_slice())
            }
        });
        let rows = match S::open(files.clone(), epoch) {
            Err(OpenError::CannotRecover) if must_refuse && files.edits() == 0 => return Ok(()),
            Ok(store) if !must_refuse => store.entries(),
            _ => return Err(fail(Rule::Refusal)),
        };
        let end = self
            .corrupt
            .as_ref()
            .map_or(self.prefixes.len(), |(damaged, _)| *damaged);
        let floor = self
            .flushed
            .iter()
            .copied()
            .rfind(|&index| index < end)
            .unwrap_or(0);
        let prefix = self.prefixes[..end]
            .iter()
            .rposition(|prefix| *prefix == rows)
            .ok_or_else(|| fail(Rule::WholePrefix))?;
        if prefix < floor {
            return Err(fail(Rule::Strict));
        }
        let (key, place) = (0u64..)
            .map(|n| n.to_le_bytes().to_vec())
            .find_map(|key| {
                rows.binary_search_by(|(existing, _)| existing.cmp(&key))
                    .err()
                    .map(|place| (key, place))
            })
            .expect("finite row set");
        let mut committed = rows.clone();
        committed.insert(place, (key.clone(), vec![1]));
        let mut repaired = BTreeSet::new();
        let after = ("repair/after".into(), None, files.crash());
        for (point, call, crash) in points(&files, "repair").chain([after]) {
            if let Some(call) = call {
                let attempt = Files::from_image(image.clone());
                attempt.take_trace(false);
                attempt.fail_at(call, Refusal::NoSpace);
                let refused = matches!(
                    S::open(attempt.clone(), epoch),
                    Err(OpenError::File(Refusal::NoSpace) | OpenError::Repair(Refusal::NoSpace))
                );
                check_refused::<S>(
                    attempt,
                    call,
                    refused,
                    epoch,
                    |actual| actual == rows,
                    &format!("refuse/{point}"),
                    images,
                )?;
            }
            for (image, path) in images(&crash, &point) {
                if !repaired.insert(image.clone()) {
                    continue;
                }
                let branch = format!("{point};{path}");
                let fail = |rule| (rule, format!(";{branch}"));
                let files = Files::from_image(image.clone());
                let mut store = S::open(files.clone(), epoch).map_err(|_| fail(Rule::Strict))?;
                if store.entries() != rows {
                    return Err(fail(Rule::Strict));
                }
                files.take_trace(false);
                let edits = [Edit::Put(key.clone(), vec![1])];
                store
                    .commit(Durability::Strict, &edits)
                    .map_err(|_| fail(Rule::Refusal))?;
                if store.entries() != committed {
                    return Err(fail(Rule::WholePrefix));
                }
                let after = ("commit/ack".into(), None, files.crash());
                for (point, call, crash) in points(&files, "commit").chain([after]) {
                    let route = format!("{branch};{point}");
                    if let Some(call) = call {
                        let attempt = Files::from_image(image.clone());
                        let mut writer =
                            S::open(attempt.clone(), epoch).map_err(|_| fail(Rule::Refusal))?;
                        attempt.take_trace(false);
                        attempt.fail_at(call, Refusal::NoSpace);
                        let refused = writer.commit(Durability::Strict, &edits)
                            == Err(Refusal::NoSpace)
                            && writer.entries() == rows;
                        check_refused::<S>(
                            attempt,
                            call,
                            refused,
                            epoch,
                            |actual| actual == rows || actual == committed,
                            &format!("{branch};refuse/{point}"),
                            images,
                        )?;
                    }
                    for (image, path) in images(&crash, &route) {
                        let valid = S::open(Files::from_image(image), epoch).is_ok_and(|store| {
                            let actual = store.entries();
                            actual == committed || (point != "commit/ack" && actual == rows)
                        });
                        if !valid {
                            return Err((Rule::Strict, format!(";{route};{path}")));
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

fn check_refused<S: Subject>(
    files: Files,
    call: usize,
    refused: bool,
    epoch: u64,
    accepts: impl Fn(Rows) -> bool,
    branch: &str,
    images: &mut impl FnMut(&Crash, &str) -> Images,
) -> Result<(), (Rule, String)> {
    if !refused || files.take_trace(false).last().map(|point| point.0) != Some(call) {
        return Err((Rule::Refusal, format!(";{branch}")));
    }
    for (image, path) in images(&files.crash(), branch) {
        if !S::open(Files::from_image(image), epoch).is_ok_and(|store| accepts(store.entries())) {
            return Err((Rule::Strict, format!(";{branch};{path}")));
        }
    }
    Ok(())
}

fn points<'a>(
    files: &Files,
    phase: &'a str,
) -> impl Iterator<Item = (String, Option<usize>, Crash)> + use<'a> {
    files
        .take_trace(false)
        .into_iter()
        .map(move |(call, kind, crash)| {
            let mutation = matches!(kind, Some(Call::Write | Call::Truncate | Call::Flush));
            let point = match kind {
                Some(kind) => format!("{phase}/{call}/{kind:?}"),
                None => format!("{phase}/{call}/ReadOnly"),
            };
            (point, mutation.then_some(call), crash)
        })
}

#[allow(
    clippy::result_large_err,
    reason = "The explorer and visitor pass the same inline finding through on failure."
)]
fn drive<S: Subject>(
    seed: u64,
    script: &[Step],
    mut visit: impl FnMut(&str, Crash, &Oracle, &mut Report) -> Result<(), Finding>,
) -> Result<Report, Finding> {
    let mut report = Report::default();
    let files = Files::default();
    files.take_trace(true);
    let mut first =
        S::open(files.clone(), 1).map_err(|_| finding(seed, "setup", "-", Rule::Input, report))?;
    let mut next = None;
    let mut oracle = Oracle {
        epoch: 1,
        prefixes: vec![Vec::new()],
        flushed: vec![0],
        corrupt: None,
    };
    for (point, _, crash) in
        points(&files, "initial").chain([("initial/after".into(), None, files.crash())])
    {
        visit(&point, crash, &oracle, &mut report)?;
    }
    let mut stopped = false;
    for (index, step) in script.iter().enumerate() {
        let boundary = format!("{index}/before");
        let after = format!("{index}/after");
        let invalid = || finding(seed, &boundary, "-", Rule::Input, report);
        let mut accepted = None;
        let writer = next.as_mut().unwrap_or(&mut first);
        match step {
            Step::Commit(durability, edits) if stopped => {
                let before = files.edits();
                let rows = writer.entries();
                if writer.commit(*durability, edits).is_ok()
                    || files.edits() != before
                    || writer.entries() != rows
                {
                    return Err(finding(seed, &after, "-", Rule::Refusal, report));
                }
            }
            Step::Refuse(call @ (Call::Write | Call::Flush), durability, edits) if !stopped => {
                let before = writer.entries();
                files.refuse_next(*call);
                if writer.commit(*durability, edits).is_ok()
                    || files.refusal_pending()
                    || writer.entries() != before
                {
                    return Err(finding(seed, &after, "-", Rule::Refusal, report));
                }
                stopped = true;
                // The failed operation may still be wholly present after a crash.
                oracle.include(edits);
            }
            Step::Commit(durability, edits) => {
                writer.commit(*durability, edits).map_err(|_| invalid())?;
                accepted = Some((*durability, edits.as_slice()));
            }
            Step::Takeover(epoch) if next.is_none() && *epoch > oracle.epoch => {
                next = Some(S::open(files.clone(), *epoch).map_err(|_| invalid())?);
                oracle.epoch = *epoch;
                stopped = false;
            }
            Step::Stale(durability, edits) if next.is_some() => {
                let before = files.edits();
                if first.commit(*durability, edits).is_ok() || before != files.edits() {
                    return Err(finding(seed, &after, "-", Rule::Fence, report));
                }
            }
            Step::Corrupt {
                commit,
                file,
                offset,
                bit,
                ..
            }
            | Step::CorruptAfterFlush {
                commit,
                file,
                offset,
                bit,
                ..
            } if (1..oracle.prefixes.len()).contains(commit) => {
                let proof = match step {
                    Step::Corrupt { must_refuse, .. } => Proof::Fixed(*must_refuse),
                    Step::CorruptAfterFlush { witness, .. }
                        if witness.start.is_multiple_of(UNIT)
                            && !witness.is_empty()
                            && witness.start as u64 > *offset =>
                    {
                        let bytes = files.bytes(*file, witness.clone()).ok_or_else(invalid)?;
                        Proof::Record(*file, witness.start, bytes)
                    }
                    _ => return Err(invalid()),
                };
                let damaged = files
                    .crash()
                    .flipped(*file, *offset, *bit)
                    .ok_or_else(invalid)?;
                oracle.corrupt = Some((*commit, proof));
                visit(&boundary, damaged, &oracle, &mut report)?;
                oracle.corrupt = None;
                continue;
            }
            _ => return Err(invalid()),
        }
        if let Some((_, edits)) = accepted {
            oracle.include(edits);
        }
        for (point, _, crash) in points(&files, &index.to_string()) {
            visit(&point, crash, &oracle, &mut report)?;
        }
        if let Some((Durability::Strict, _)) = accepted {
            oracle.flushed.push(oracle.prefixes.len() - 1);
        }
        if let (Step::Takeover(_), Some(writer)) = (step, &next) {
            let rows = writer.entries();
            let floor = *oracle.flushed.last().unwrap();
            let selected = oracle.prefixes[floor..]
                .iter()
                .rposition(|prefix| *prefix == rows)
                .ok_or_else(|| finding(seed, &after, "-", Rule::WholePrefix, report))?
                + floor;
            oracle.prefixes.truncate(selected + 1);
            oracle.flushed.push(selected);
        }
        visit(&after, files.crash(), &oracle, &mut report)?;
    }
    Ok(report.totals())
}

fn finding(seed: u64, point: &str, choices: &str, rule: Rule, report: Report) -> Finding {
    Finding {
        line: format!("seed={seed} point={point} choices={choices} rule={rule:?}"),
        rule,
        report: report.totals(),
    }
}
