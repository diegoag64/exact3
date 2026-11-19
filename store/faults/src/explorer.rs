use crate::*;
use std::collections::{BTreeMap, BTreeSet};

pub fn generated(seed: u64, count: u16) -> Vec<Step> {
    let mut rng = Random(seed);
    let refusal = (count >= 4).then(|| count - 3);
    (0..count)
        .map(|index| {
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

pub fn explore<S: Subject>(seed: u64, script: &[Step], limits: Limits) -> Result<Report, Finding> {
    drive::<S>(seed, script, |point, crash, oracle, report| {
        let point_seed = point
            .bytes()
            .fold(seed, |n, b| n.rotate_left(7) ^ u64::from(b));
        let mut images = |crash: &Crash, branch: &str| {
            let seed = branch
                .bytes()
                .fold(point_seed, |n, b| n.rotate_left(7) ^ u64::from(b));
            let states = crash.states(seed, limits.exhaustive, limits.samples);
            let (points, count) = if states.exhaustive {
                (&mut report.exhaustive_points, &mut report.exhaustive_states)
            } else {
                (&mut report.sampled_points, &mut report.sampled_states)
            };
            *points += 1;
            *count += states.images.len();
            states.images
        };
        for (image, choices) in images(&crash, "") {
            if let Err((rule, suffix)) = oracle.check::<S>(image, &mut images) {
                return Err(finding(
                    seed,
                    point,
                    &format!("{choices}{suffix}"),
                    rule,
                    *report,
                ));
            }
        }
        Ok(())
    })
}

/// Rebuilds the crash from a counterexample and the original script.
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
        if let Err((rule, suffix)) = oracle.check::<S>(image, &mut |crash, branch| {
            let selected = || {
                let path = inner
                    .strip_prefix(branch)?
                    .strip_prefix(';')?
                    .split(';')
                    .next()?;
                Some((crash.resolve(path)?, path.to_owned()))
            };
            selected().into_iter().collect()
        }) {
            return Err(finding(
                seed,
                point,
                &format!("{outer}{suffix}"),
                rule,
                *report,
            ));
        }
        Ok(())
    })
    .err()
    .filter(|failure| failure.line == line)
}

type Images = BTreeMap<Image, String>;

struct Oracle {
    epoch: u64,
    rows: BTreeMap<Vec<u8>, Vec<u8>>,
    prefixes: Vec<Rows>,
    flushed: Vec<usize>,
    corrupt: Option<(usize, bool)>,
}

impl Oracle {
    fn include(&mut self, edits: &[Edit]) {
        for edit in edits {
            match edit {
                Edit::Put(key, value) => {
                    self.rows.insert(key.clone(), value.clone());
                }
                Edit::Delete(key) => {
                    self.rows.remove(key);
                }
            }
        }
        self.prefixes.push(self.rows.clone().into_iter().collect());
    }

    fn check<S: Subject>(
        &self,
        image: Image,
        images: &mut impl FnMut(&Crash, &str) -> Images,
    ) -> Result<(), (Rule, String)> {
        let fail = |rule| (rule, String::new());
        let files = Files::from_image(image);
        files.take_trace();
        let epoch = self.epoch.saturating_add(1);
        let rows = match S::open(files.clone(), epoch) {
            Err(OpenError::CannotRecover)
                if self.corrupt.is_some_and(|(_, required)| required) && files.edits() == 0 =>
            {
                return Ok(())
            }
            Err(_) => return Err(fail(Rule::Refusal)),
            Ok(_) if self.corrupt.is_some_and(|(_, required)| required) => {
                return Err(fail(Rule::Refusal))
            }
            Ok(store) => store.entries(),
        };
        let end = self
            .corrupt
            .map_or(self.prefixes.len(), |(damaged, _)| damaged);
        let damaged_group = self.flushed.iter().copied().find(|&index| index >= end);
        let floor = self
            .flushed
            .iter()
            .copied()
            .rfind(|&index| Some(index) != damaged_group)
            .unwrap_or(0);
        if !self.prefixes[..end].contains(&rows) {
            return Err(fail(Rule::WholePrefix));
        }
        if !self
            .prefixes
            .get(floor..end)
            .is_some_and(|prefixes| prefixes.contains(&rows))
        {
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
        let after = ("repair/after".into(), files.crash());
        for (point, crash) in points(&files, "repair").chain([after]) {
            for (image, path) in images(&crash, &point) {
                if !repaired.insert(image.clone()) {
                    continue;
                }
                let branch = format!("{point};{path}");
                let fail = |rule| (rule, format!(";{branch}"));
                let files = Files::from_image(image);
                let mut store = S::open(files.clone(), epoch).map_err(|_| fail(Rule::Strict))?;
                if store.entries() != rows {
                    return Err(fail(Rule::Strict));
                }
                files.take_trace();
                store
                    .commit(Durability::Strict, &[Edit::Put(key.clone(), vec![1])])
                    .map_err(|_| fail(Rule::Refusal))?;
                if store.entries() != committed {
                    return Err(fail(Rule::WholePrefix));
                }
                let after = ("commit/ack".into(), files.crash());
                for (point, crash) in points(&files, "commit").chain([after]) {
                    let route = format!("{branch};{point}");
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

fn points<'a>(files: &Files, phase: &'a str) -> impl Iterator<Item = (String, Crash)> + use<'a> {
    files
        .take_trace()
        .into_iter()
        .map(move |(call, kind, crash)| (format!("{phase}/{call}/{kind:?}"), crash))
}

fn drive<S: Subject>(
    seed: u64,
    script: &[Step],
    mut visit: impl FnMut(&str, Crash, &Oracle, &mut Report) -> Result<(), Finding>,
) -> Result<Report, Finding> {
    let mut report = Report::default();
    let files = Files::default();
    let mut first =
        S::open(files.clone(), 1).map_err(|_| finding(seed, "setup", "-", Rule::Input, report))?;
    let mut next = None;
    let mut oracle = Oracle {
        epoch: 1,
        rows: BTreeMap::new(),
        prefixes: vec![Vec::new()],
        flushed: vec![0],
        corrupt: None,
    };
    files.take_trace();
    let mut stopped = false;
    for (index, step) in script.iter().enumerate() {
        let boundary = format!("{index}/before");
        let after = format!("{index}/after");
        let invalid = || finding(seed, &boundary, "-", Rule::Input, report);
        let mut accepted = None;
        match step {
            Step::Commit(durability, edits) if stopped => {
                let writer = next.as_mut().unwrap_or(&mut first);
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
                let writer = next.as_mut().unwrap_or(&mut first);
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
                next.as_mut()
                    .unwrap_or(&mut first)
                    .commit(*durability, edits)
                    .map_err(|_| invalid())?;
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
                must_refuse,
            } if (1..oracle.prefixes.len()).contains(commit) => {
                let damaged = files
                    .crash()
                    .flipped(*file, *offset, *bit)
                    .ok_or_else(invalid)?;
                oracle.corrupt = Some((*commit, *must_refuse));
                visit(&boundary, damaged, &oracle, &mut report)?;
                oracle.corrupt = None;
                continue;
            }
            _ => return Err(invalid()),
        }
        if let Some((_, edits)) = accepted {
            oracle.include(edits);
        }
        for (call, kind, crash) in files.take_trace() {
            visit(
                &format!("{index}/{call}/{kind:?}"),
                crash,
                &oracle,
                &mut report,
            )?;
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
            oracle.rows = rows.into_iter().collect();
        }
        visit(&after, files.crash(), &oracle, &mut report)?;
    }
    Ok(report)
}

fn finding(seed: u64, point: &str, choices: &str, rule: Rule, report: Report) -> Finding {
    Finding {
        line: format!("seed={seed} point={point} choices={choices} rule={rule:?}"),
        rule,
        report,
    }
}
