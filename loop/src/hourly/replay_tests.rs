use super::super::super::{self as hourly, schedule, Command};
use crate::units::Units;
use serde::Deserialize;

#[derive(Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Evidence {
    #[default]
    Measured,
    Apportioned,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Timing {
    command: String,
    #[serde(default)]
    build_prepare: Option<String>,
    seconds: f64,
    build_seconds: f64,
    #[serde(default)]
    evidence: Evidence,
}

fn recorded_duration<'a>(
    timings: &'a [Timing],
    command: &str,
    build_prepare: Option<&str>,
) -> Result<&'a Timing, String> {
    timings.iter().rev().find(|t| t.command == command && t.build_prepare.as_deref() == build_prepare)
        .ok_or_else(|| format!("recorded duration missing for {command}; build_prepare={build_prepare:?}; record fresh phase durations"))
}

#[test]
fn changed_preparation_requires_a_fresh_recorded_duration() {
    let timings = [Timing {
        command: "true".into(),
        build_prepare: Some("true".into()),
        seconds: 1.0,
        build_seconds: 2.0,
        evidence: Evidence::Measured,
    }];
    assert!(recorded_duration(&timings, "true", Some("true")).is_ok());
    let refusal = recorded_duration(&timings, "true", Some("false")).err();
    assert!(
        refusal.as_deref().is_some_and(|r| r.contains("true")),
        "changed preparation reused its duration"
    );
}

type Run = (usize, f64, f64);

fn replay(jobs: &[schedule::Job], durations: &[f64], early: &[bool], compile: f64) -> Vec<Run> {
    let compilation = jobs.len() - 1;
    let mut pending: Vec<_> = (0..compilation).collect();
    let mut active = vec![(compilation, compile)];
    let mut runs = vec![(compilation, 0.0, compile)];
    let mut completed = vec![false; jobs.len()];
    let mut now = 0.0;
    let mut visits = 0_u64;
    while !pending.is_empty() || !active.is_empty() {
        while active.len() < 18 {
            let building = active.iter().any(|r| r.0 == compilation);
            let eligible: Vec<_> = pending
                .iter()
                .copied()
                .filter(|&i| (early[i] || !building) && jobs[i].after.iter().all(|&p| completed[p]))
                .collect();
            let indices: Vec<_> = active.iter().map(|r| r.0).collect();
            let Some(i) = schedule::next_counted(jobs, &eligible, &indices, false, || visits += 1)
            else {
                break;
            };
            pending.retain(|&j| j != i);
            let end = now + durations[i];
            runs.push((i, now, end));
            active.push((i, end));
        }
        now = active.iter().map(|r| r.1).min_by(f64::total_cmp).expect("schedule progresses");
        for &(i, end) in &active {
            completed[i] |= end <= now;
        }
        active.retain(|r| r.1 > now);
    }
    let n = jobs.len() as u64;
    let resources = jobs.iter().map(|j| j.exclusive.len() + j.reads.len()).max().unwrap() as u64;
    assert!(visits <= 2 * n * n * 19 * (resources + 1).pow(2));
    println!("REPLAY_WORK rows={n} visits={visits}");
    runs
}

fn accepts(
    jobs: &[schedule::Job],
    durations: &[f64],
    runs: &[Run],
    early: &[bool],
    ceiling: f64,
) -> bool {
    let candidates: Vec<_> =
        early.iter().enumerate().filter(|(_, e)| **e).map(|(i, _)| i).collect();
    schedule::next(jobs, &candidates, &[jobs.len() - 1]).is_some()
        && runs.len() == jobs.len()
        && (0..jobs.len()).all(|i| runs.iter().filter(|r| r.0 == i).count() == 1)
        && runs.iter().all(|&(i, start, end)| {
            end <= ceiling
                && (end - start - durations[i]).abs() < 0.000001
                && end >= start
                && jobs[i].after.iter().all(|p| runs.iter().any(|r| r.0 == *p && r.2 <= start))
                && runs.iter().all(|&(j, a, b)| {
                    i == j
                        || start >= b
                        || a >= end
                        || !jobs[i].quiet
                            && !jobs[j].quiet
                            && !jobs[i].exclusive.iter().any(|r| jobs[j].reads.contains(r))
                            && !jobs[j].exclusive.iter().any(|r| jobs[i].reads.contains(r))
                            && !jobs[i].exclusive.iter().any(|r| r == "checkout")
                            && !jobs[j].exclusive.iter().any(|r| r == "checkout")
                })
                && jobs[i].exclusive.iter().all(|resource| {
                    runs.iter()
                        .filter(|&&(j, a, b)| {
                            a <= start && start < b && jobs[j].exclusive.contains(resource)
                        })
                        .map(
                            |&(j, _, _)| {
                                if resource == "simulator" {
                                    jobs[j].simulator_slots
                                } else {
                                    1
                                }
                            },
                        )
                        .sum::<usize>()
                        <= if resource == "simulator" { jobs[i].simulator_limit } else { 1 }
                })
        })
}

fn finish(runs: &[Run]) -> f64 {
    runs.iter().map(|r| r.2).max_by(f64::total_cmp).unwrap()
}

fn simulator_chain(jobs: &[schedule::Job], durations: &[f64]) -> (f64, f64) {
    let (mut jobs, mut durations): (Vec<_>, Vec<_>) = jobs
        .iter()
        .zip(durations)
        .filter(|(job, _)| job.exclusive.iter().any(|r| r == "simulator"))
        .map(|(job, &duration)| {
            let mut job = job.clone();
            job.after.clear();
            (job, duration)
        })
        .unzip();
    let sum = durations.iter().sum();
    jobs.push(schedule::Job::default());
    durations.push(0.0);
    let runs = replay(&jobs, &durations, &vec![true; jobs.len()], 0.0);
    (finish(&runs), sum)
}

fn accepts_simulator_chain(jobs: &[schedule::Job], durations: &[f64]) -> Result<(), String> {
    let (chain, sum) = simulator_chain(jobs, durations);
    println!("SIMULATOR_CHAIN chain={chain:.3}s sum={sum:.3}s share={:.2}%", 100.0 * chain / sum);
    if sum > 0.0 && chain <= 0.55 * sum {
        Ok(())
    } else {
        Err(format!("simulator chain {chain:.3}s exceeds 55% of {sum:.3}s"))
    }
}

fn print_critical_paths(jobs: &[schedule::Job], runs: &[Run], durations: &[f64], cold: bool) {
    let mut endpoints: Vec<_> = runs.iter().copied().filter(|r| durations[r.0] > 0.0).collect();
    endpoints.sort_by(|a, b| b.2.total_cmp(&a.2));
    let mut reported = std::collections::BTreeSet::new();
    let mut chains = 0;
    for (last, start, stop) in endpoints {
        if reported.contains(&last) {
            continue;
        }
        let mut current = last;
        let mut end = start;
        let mut chain = vec![(start, stop, durations[last], jobs[last].command.as_str())];
        reported.insert(last);
        while let Some(&(i, start, stop)) = runs
            .iter()
            .filter(|r| (r.2 - end).abs() < 0.000001 && durations[r.0] > 0.0)
            .max_by(|a, b| {
                let blocks = |i: usize| {
                    i == jobs.len() - 1
                        || jobs[i].quiet
                        || jobs[current].quiet
                        || jobs[i].exclusive.iter().any(|resource| {
                            jobs[current].exclusive.contains(resource)
                                || jobs[current].reads.contains(resource)
                        })
                        || jobs[i]
                            .reads
                            .iter()
                            .any(|resource| jobs[current].exclusive.contains(resource))
                };
                blocks(a.0)
                    .cmp(&blocks(b.0))
                    .then_with(|| durations[a.0].total_cmp(&durations[b.0]))
            })
        {
            chain.push((start, stop, durations[i], jobs[i].command.as_str()));
            end = start;
            current = i;
            reported.insert(i);
        }
        chain.reverse();
        println!(
            "CRITICAL_PATH {} {} {stop:.6} {}",
            if cold { "cold" } else { "warm" },
            chains + 1,
            serde_json::to_string(&chain).unwrap()
        );
        chains += 1;
        if chains == 3 {
            break;
        }
    }
}

pub(super) fn acceptance() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let units = Units::load(root, None).unwrap();
    let commands: Vec<Command> = hourly::commands_for(&units);
    let mut timings: Vec<Timing> = serde_json::from_str(include_str!("recorded.json")).unwrap();
    assert_eq!(timings.len(), 255);
    timings.extend(
        serde_json::from_str::<Vec<Timing>>(include_str!("recorded-additions.json")).unwrap(),
    );
    let preparation =
        |c: &Command| hourly::unit_for(&units, c).and_then(|u| u.build_prepare.as_deref());
    let mut jobs = hourly::jobs_for(&units, &commands);
    let early: Vec<_> =
        commands.iter().zip(&jobs).map(|(c, j)| hourly::early_row(&units, c, j)).collect();
    let missing: Vec<_> = commands
        .iter()
        .filter_map(|c| recorded_duration(&timings, &c.command, preparation(c)).err())
        .collect();
    println!("UNMEASURED_ROWS {missing:?}");
    assert!(missing.is_empty(), "record fresh evidence: {missing:?}");
    let rows: Vec<_> = commands
        .iter()
        .map(|c| recorded_duration(&timings, &c.command, preparation(c)).unwrap())
        .collect();
    let retired: Vec<_> = timings
        .iter()
        .filter(|t| {
            !commands
                .iter()
                .any(|c| c.command == t.command && preparation(c) == t.build_prepare.as_deref())
        })
        .map(|t| (&t.command, &t.build_prepare))
        .collect();
    let superseded = timings
        .iter()
        .enumerate()
        .filter(|(i, t)| {
            timings[i + 1..]
                .iter()
                .any(|later| later.command == t.command && later.build_prepare == t.build_prepare)
        })
        .count();
    let retired = retired.into_iter().collect::<std::collections::BTreeSet<_>>().len();
    assert_eq!(rows.len() + retired + superseded, timings.len());
    println!(
        "REPLAY_COVERAGE original=255 supplemental={} retired={retired} superseded={superseded} current={}",
        timings.len() - 255,
        rows.len()
    );
    for (i, (command, job)) in commands.iter().zip(&mut jobs).enumerate() {
        let unit = hourly::unit_for(&units, command);
        if !early[i]
            && !unit.is_some_and(hourly::product_phase)
            && hourly::artifact_key(unit, unit.map_or(command.command.as_str(), |u| &u.check))
                .is_some()
        {
            job.reads.push("build-directory".into());
        }
    }
    assert!(jobs.iter().any(|j| !j.reads.is_empty()), "the real replay must protect readers");
    println!(
        "SHARED_WRITERS {}",
        serde_json::to_string(
            &jobs
                .iter()
                .filter(|j| j.exclusive.iter().any(|r| r == "build-directory"))
                .map(|j| &j.command)
                .collect::<Vec<_>>()
        )
        .unwrap()
    );
    println!(
        "SHARED_READERS {}",
        serde_json::to_string(
            &jobs.iter().filter(|j| !j.reads.is_empty()).map(|j| &j.command).collect::<Vec<_>>()
        )
        .unwrap()
    );
    jobs.push(hourly::compilation_job(&units, &commands, &jobs, &early));
    jobs.last_mut().unwrap().command = "shared Cargo compilation".into();
    for cold in [false, true] {
        let compile_for = |estimates| {
            if !cold {
                return 0.0;
            }
            rows.iter()
                .enumerate()
                .filter(|(i, timing)| {
                    (estimates || timing.evidence == Evidence::Measured)
                        && !early[*i]
                        && hourly::unit_for(&units, &commands[*i])
                            .is_none_or(|u| u.build_prepare.is_none())
                })
                .map(|(_, t)| t.build_seconds)
                .sum::<f64>()
        };
        let compile = compile_for(true);
        // Tool path exports subdivide the tool work already inside these recorded commands.
        let mut durations: Vec<_> = rows
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let unit = hourly::unit_for(&units, &commands[i]);
                if unit.is_some_and(|u| u.warm) {
                    0.0
                } else {
                    t.seconds
                        + if early[i] || unit.is_some_and(|u| u.build_prepare.is_some()) {
                            t.build_seconds
                        } else {
                            0.0
                        }
                }
            })
            .collect();
        durations.push(compile);
        let runs = replay(&jobs, &durations, &early, compile);
        let temperature = if cold { "cold" } else { "warm" };
        let measured_compile = compile_for(false);
        let mut measured_jobs = jobs.clone();
        let mut measured = durations.clone();
        let mut apportioned = 0;
        for (i, t) in rows.iter().enumerate() {
            if t.evidence == Evidence::Apportioned {
                measured_jobs[i].seconds = 0.0;
                measured[i] = 0.0;
                apportioned += 1;
            }
        }
        *measured.last_mut().unwrap() = measured_compile;
        let measured_runs = replay(&measured_jobs, &measured, &early, measured_compile);
        // Both ceilings round up the cold replay of the merged table.
        let measured_ceiling = 4015.0;
        let ceiling = 6292.0;
        println!("REPLAY_MAKESPAN {temperature} {:.6}", finish(&runs));
        println!(
            "MEASURED_REPLAY {temperature} {:.6} apportioned={apportioned}",
            finish(&measured_runs)
        );
        assert!(accepts(&jobs, &durations, &runs, &early, ceiling));
        assert!(accepts(&measured_jobs, &measured, &measured_runs, &early, measured_ceiling));
        accepts_simulator_chain(&measured_jobs, &measured).unwrap();
        let makespan = finish(&runs);
        assert!(
            jobs.iter()
                .take(rows.len())
                .filter(|j| j.exclusive.iter().any(|r| r == "build-directory"))
                .count()
                <= 100 // The typed simulator and native navigation checks own their builds.
        );
        assert!(jobs
            .iter()
            .enumerate()
            .all(|(i, j)| early.get(i) != Some(&true) || j.reads.is_empty()));
        let mut restored = measured_jobs.clone();
        for job in restored.iter_mut().filter(|j| j.exclusive.iter().any(|r| r == "simulator")) {
            job.exclusive.push("serial-simulator-builds".into());
        }
        let refusal = accepts_simulator_chain(&restored, &measured).unwrap_err();
        assert!(refusal.contains("exceeds 55%"), "restoring serial build ownership: {refusal}");
        print_critical_paths(&jobs, &runs, &durations, cold);
        println!("REAL_REPLAY {} rows={} readers={} shared-writers={} early={} compile={compile:.3}s makespan={makespan:.3}s",
            if cold { "cold" } else { "warm" }, rows.len(), jobs.iter().filter(|j| !j.reads.is_empty()).count(),
            jobs.iter().take(rows.len()).filter(|j| j.exclusive.iter().any(|r| r == "build-directory")).count(), early.iter().filter(|&&e| e).count());
        assert!(!accepts(&jobs, &durations, &runs[1..], &early, ceiling), "omitted row seed");
        let simulator: Vec<_> = jobs
            .iter()
            .enumerate()
            .filter(|(_, j)| j.exclusive.iter().any(|r| r == "simulator"))
            .take(units.simulator_limit + 1)
            .map(|(i, _)| i)
            .collect();
        assert_eq!(simulator.len(), units.simulator_limit + 1);
        let mut third = runs.clone();
        for row in &mut third {
            if simulator.contains(&row.0) {
                row.1 = 0.0;
                row.2 = durations[row.0];
            }
        }
        assert!(
            !accepts(&jobs, &durations, &third, &early, ceiling),
            "third simulator holder seed"
        );
        let writers: Vec<_> = jobs
            .iter()
            .enumerate()
            .filter(|(i, job)| {
                durations[*i] > 0.0
                    && job.exclusive.iter().any(|r| r == "build-directory")
                    && job.reads.is_empty()
                    && !job.quiet
            })
            .take(2)
            .map(|(i, _)| i)
            .collect();
        assert_eq!(writers.len(), 2);
        let mut concurrent_writers = runs.clone();
        for row in &mut concurrent_writers {
            if writers.contains(&row.0) {
                row.1 = 0.0;
                row.2 = durations[row.0];
            }
        }
        assert!(
            !accepts(&jobs, &durations, &concurrent_writers, &early, ceiling),
            "two writers of build-directory must be refused"
        );
        let reader = jobs
            .iter()
            .enumerate()
            .position(|(i, j)| !j.reads.is_empty() && durations[i] > 0.0)
            .unwrap();
        let writer = jobs
            .iter()
            .enumerate()
            .find(|(i, j)| {
                *i != reader
                    && j.exclusive.iter().any(|r| r == "build-directory")
                    && durations[*i] > 0.0
            })
            .unwrap()
            .0;
        let mut overlap = runs.clone();
        for row in &mut overlap {
            if row.0 == reader || row.0 == writer {
                row.1 = 0.0;
                row.2 = durations[row.0];
            }
        }
        assert!(
            !accepts(&jobs, &durations, &overlap, &early, ceiling),
            "reader overlaps writer seed"
        );
        let mut serial = jobs.clone();
        for (i, job) in serial.iter_mut().enumerate() {
            if early.get(i) == Some(&true) || !job.exclusive.is_empty() {
                job.exclusive.push("all-builders".into());
            }
        }
        let serialized = replay(&serial, &durations, &early, compile);
        println!(
            "SERIAL_BUILDERS_SEED {} {:.3}s",
            if cold { "cold" } else { "warm" },
            finish(&serialized)
        );
        assert!(!accepts(&serial, &durations, &serialized, &early, ceiling), "global builder serialization refuses the declared early admission even when makespan is unchanged");
    }
}
