use super::super::super::{self as hourly, schedule, Command};
use crate::units::Units;
use std::collections::BTreeSet;

use crate::hourly::timings::{Evidence, Timings, FILE, RECORDED};

const CEILINGS: &str = include_str!("replay-ceilings.toml");
const FOLD_MARGIN_SECONDS: f64 = 60.0;

fn limits(text: &str) -> (u64, u64) {
    (bound(text, "seconds"), bound(text, "shared_writers"))
}

fn bound(text: &str, name: &str) -> u64 {
    let [seconds, writers, measured] = crate::pieces::replay_bounds(text).unwrap();
    (match name {
        "seconds" => seconds,
        "shared_writers" => writers,
        "measured_seconds" => measured,
        _ => panic!("unknown replay bound {name}"),
    }) as u64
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
    check_replay(&units, RECORDED, CEILINGS);
}

fn check_replay(
    units: &Units,
    records: &str,
    ceilings: &str,
) -> BTreeSet<(String, Option<String>)> {
    let commands: Vec<Command> = hourly::commands_for(units);
    let collisions = hourly::timings::collisions(units, &commands);
    assert!(collisions.is_empty(), "{}", collisions.join("\n"));
    let timings = Timings::parse(records, || {}).unwrap();
    let (ceiling, writers) = limits(ceilings);
    let measured_ceiling = bound(ceilings, "measured_seconds") as f64;
    let ceiling = ceiling as f64;
    let mut jobs = hourly::jobs_with_timings(units, &commands, &timings);
    let early: Vec<_> =
        commands.iter().zip(&jobs).map(|(c, j)| hourly::early_row(units, c, j)).collect();
    let rows: Vec<_> = commands
        .iter()
        .map(|c| {
            let identity = hourly::timings::identity(c, hourly::unit_for(units, c));
            timings.get(identity).unwrap_or_else(|| {
                panic!("missing replay timing for {identity:?}; run scripts/gate against the revision that changed the declaration")
            })
        })
        .collect();
    let provisional: BTreeSet<_> = rows
        .iter()
        .filter(|t| t.evidence == Evidence::Apportioned)
        .map(|t| (t.command.clone(), t.build_prepare.clone()))
        .collect();
    println!("APPORTIONED_ROWS {}", serde_json::to_string(&provisional).unwrap());
    for (i, (command, job)) in commands.iter().zip(&mut jobs).enumerate() {
        let unit = hourly::unit_for(units, command);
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
    jobs.push(hourly::compilation_job(units, &commands, &jobs, &early));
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
                        && hourly::unit_for(units, &commands[*i])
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
                let unit = hourly::unit_for(units, &commands[i]);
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
        for (i, t) in rows.iter().enumerate() {
            if t.evidence == Evidence::Apportioned {
                measured_jobs[i].seconds = 0.0;
                measured[i] = 0.0;
            }
        }
        *measured.last_mut().unwrap() = measured_compile;
        let measured_runs = replay(&measured_jobs, &measured, &early, measured_compile);
        // Both ceilings round up the cold replay of the merged table.
        println!("REPLAY_MAKESPAN {temperature} {:.6}", finish(&runs));
        println!(
            "MEASURED_REPLAY {temperature} {:.6} apportioned={}",
            finish(&measured_runs),
            provisional.len()
        );
        assert!(accepts(&jobs, &durations, &runs, &early, ceiling));
        assert!(accepts(&measured_jobs, &measured, &measured_runs, &early, measured_ceiling));
        accepts_simulator_chain(&measured_jobs, &measured).unwrap();
        let makespan = finish(&runs);
        if ceiling - makespan > FOLD_MARGIN_SECONDS {
            println!("REPLAY_FOLD replay-ceilings.toml {ceiling}s exceeds the {makespan:.3}s reading by more than {FOLD_MARGIN_SECONDS}s");
        }
        assert!(
            jobs.iter()
                .take(rows.len())
                .filter(|j| j.exclusive.iter().any(|r| r == "build-directory"))
                .count()
                <= writers as usize
        );
        assert!(jobs
            .iter()
            .enumerate()
            .all(|(i, j)| early.get(i) != Some(&true)
                || !j.reads.iter().any(|r| r == "build-directory")));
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
    provisional
}

#[test]
fn replay_records_merge_both_ways() {
    merge_records(false);
}

#[test]
fn replay_refuses_the_old_array_and_restated_scalars_by_path() {
    merge_records(true);
}

fn merge_records(legacy: bool) {
    use std::fs;
    use std::time::Instant;

    let repo = crate::tests::Repo::new();
    let root = repo.directory.path();
    let timing = if legacy { "loop/src/hourly/recorded-additions.json" } else { FILE };
    let ceiling = if legacy {
        "loop/src/hourly/replay_tests.rs"
    } else {
        "loop/src/hourly/replay-ceilings.toml"
    };
    let units = "loop/tables/units.toml";
    let readme = "loop/README.md";
    let checkout = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let attributes = fs::read_to_string(checkout.join(".gitattributes")).unwrap();
    let (base_seconds, base_writers) = limits(CEILINGS);
    let base_measured = bound(CEILINGS, "measured_seconds");
    repo.write(".gitattributes", if legacy { "pieces.toml merge=union\n" } else { &attributes });
    let row = |branch: &str, tier: &str, seconds: u64, evidence: Evidence| {
        serde_json::json!({
            "command": format!("cargo test -p leaf --lib merge_{tier}_{branch}"),
            "seconds": seconds,
            "build_seconds": 0,
            "evidence": evidence,
        })
        .to_string()
    };
    let first = row("base", "hourly", 0, Evidence::Measured);
    let old_unit =
        |branch: &str| format!("check = 'true # {branch}'\ngate = false\npaths = ['leaf']\n");
    let write = |addition: Option<(&str, u64)>| {
        if legacy {
            let extra = addition.map_or(String::new(), |(b, s)| {
                format!(",\n{}", row(b, "hourly", s, Evidence::Measured))
            });
            repo.write(timing, &format!("[\n{first}{extra}\n]\n"));
            let (branch, seconds) = addition.unwrap_or(("base", 0));
            repo.write(ceiling, &format!("let ceiling = {}.0;\n", 7346 + seconds));
            repo.write(
                units,
                &(old_unit("base") + &addition.map_or(String::new(), |_| old_unit(branch))),
            );
            let readme = root.join(readme);
            fs::write(
                readme,
                format!(
                    "The recorded replay has {} commands and {} shared writers.\n",
                    267 + u64::from(addition.is_some()),
                    100 + seconds
                ),
            )
            .unwrap();
        } else {
            let extra = addition.map_or(String::new(), |(b, s)| {
                let mut records = format!(
                    "{}\n{}\n",
                    row(b, "hourly", s, Evidence::Apportioned),
                    row(b, "blocking", 1, Evidence::Measured)
                );
                if b == "lane" {
                    records.push_str(&row("main", "hourly", 2, Evidence::Measured));
                    records.push('\n');
                }
                records
            });
            repo.write(timing, &format!("{RECORDED}{extra}"));
            let (seconds, writers, budget) = addition.map_or_else(Default::default, |(b, s)| {
                (
                    format!("  [{}, '{b} duration'],\n", s + 10),
                    format!("  [2, '{b} writers'],\n"),
                    format!("  [{s}, '{b} measurement'],\n"),
                )
            });
            repo.write(ceiling, &format!(
                "[seconds]\nceiling = {base_seconds}\ngrow = [\n{seconds}]\n\n[shared_writers]\nceiling = {base_writers}\ngrow = [\n{writers}]\n\n[measured_seconds]\nceiling = {base_measured}\ngrow = []\n"
            ));
            if let Some((branch, measured)) = addition {
                for (tier, blocking) in [("hourly", false), ("blocking", true)] {
                    let price = if blocking {
                        format!("measured_ms = {measured}\nbudget_ms = 100\n")
                    } else {
                        String::new()
                    };
                    repo.write(&format!("loop/tables/units/{branch}-{tier}.toml"), &format!(
                        "check = 'cargo test -p leaf --lib merge_{tier}_{branch}'\ngate = {blocking}\npaths = ['leaf']\n{price}"));
                }
            }
            repo.write(crate::units::EXCEPTION, &format!("name = 'fixture'\nreason = 'fixture'\nmeasured_ms = 40000\nheadroom_percent = 10\ngrow = [\n{budget}]\n"));
            repo.write(readme, include_str!("../../README.md"));
        }
    };
    write(None);
    repo.commit();
    repo.command(&["git", "branch", "lane"]);
    for (branch, seconds) in [("main", 2), ("lane", 3)] {
        repo.command(&["git", "checkout", "-q", branch]);
        write(Some((branch, seconds)));
        repo.commit();
    }
    let git = |args: &[&str]| {
        let mut cmd = crate::test_environment::command_in("git", root);
        cmd.args(args).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1");
        crate::process::program(cmd, Instant::now() + crate::tests::FIXTURE_WAIT).unwrap()
    };
    let queue = git(&["merge-tree", "--write-tree", "lane", "main"]);
    let merge = git(&["-c", "commit.gpgsign=false", "merge", "--no-edit", "main"]);
    if legacy {
        for result in [queue, merge] {
            assert!(!result.success, "old records merged unexpectedly");
            for path in [timing, ceiling, units, readme] {
                assert!(
                    result.log.contains(&format!("Merge conflict in {path}")),
                    "missing conflict for {path}: {}",
                    result.log
                );
            }
            println!("{}", result.log);
        }
        return;
    }
    assert!(queue.success && merge.success, "queue: {}\nmerge: {}", queue.log, merge.log);
    let merged = git(&["rev-parse", "HEAD^{tree}"]);
    assert_eq!(queue.log.trim(), merged.log.trim(), "the merges must produce the same tree");
    let mut actual = Units::load(checkout, None).unwrap();
    let fixture = Units::load(root, None).unwrap();
    let rows: Vec<_> = fixture
        .units
        .into_iter()
        .filter(|unit| unit.check.starts_with("cargo test -p leaf --lib merge_"))
        .collect();
    assert_eq!(rows.len(), 4);
    assert_eq!(rows.iter().filter(|row| !row.gate()).count(), 2);
    assert_eq!(rows.iter().filter(|row| row.gate()).map(|row| row.price()).sum::<u64>(), 5);
    assert_eq!(rows.iter().filter_map(|row| row.budget_ms).sum::<u64>(), 200);
    assert_eq!(fixture.exception.unwrap().bound_ms(), 44006);
    actual.units.extend(rows);
    let ceilings = fs::read_to_string(root.join(ceiling)).unwrap();
    assert_eq!(limits(&ceilings), (base_seconds + 25, base_writers + 4));
    let provisional =
        check_replay(&actual, &fs::read_to_string(root.join(timing)).unwrap(), &ceilings);
    let fixture_rows: Vec<_> = provisional
        .into_iter()
        .filter(|(command, _)| command.starts_with("cargo test -p leaf --lib merge_"))
        .collect();
    assert_eq!(fixture_rows, [("cargo test -p leaf --lib merge_hourly_lane".into(), None)]);
}

#[test]
fn replay_timing_index_bounds_work_and_refuses_duplicate_records() {
    use std::time::Instant;
    for retained in [8, 64] {
        let start = Instant::now();
        let mut rows: Vec<_> = (0..retained)
            .map(|i| format!(r#"{{"command":"test {i}","seconds":1,"build_seconds":2}}"#))
            .collect();
        let replacement = r#"{"command":"test 0","seconds":5,"build_seconds":1}"#;
        let mut visits = 0;
        let timings = Timings::parse(&rows.join("\n"), || visits += 1).unwrap();
        assert_eq!(timings.values().count(), retained);
        assert_eq!(visits, retained);
        let duplicate = format!("{}\n{replacement}", rows.join("\n"));
        let reason = Timings::parse(&duplicate, || {}).err().unwrap();
        assert!(reason.contains(&format!("{FILE}:1 and {FILE}:{}", retained + 1)), "{reason}");
        let mut repeated = 0;
        for _ in 0..2 {
            Timings::parse(&rows.join("\n"), || repeated += 1).unwrap();
        }
        assert_ne!(repeated, retained, "rebuilding the index repeats work");
        rows[0] = replacement.into();
        let timings = Timings::parse(&rows.join("\n"), || {}).unwrap();
        let chosen = timings.get(("test 0", None)).unwrap();
        assert_eq!((chosen.seconds, chosen.build_seconds), (5.0, 1.0));
        let provisional =
            r#"{"command":"test 0","seconds":9,"build_seconds":0,"evidence":"apportioned"}"#;
        rows[0] = provisional.into();
        let draft = rows.join("\n");
        for merged in [format!("{draft}\n{replacement}"), format!("{replacement}\n{draft}")] {
            let measured = Timings::parse(&merged, || {}).unwrap();
            let chosen = measured.get(("test 0", None)).unwrap();
            assert!(chosen.evidence == Evidence::Measured);
            assert_eq!((chosen.seconds, chosen.build_seconds), (5.0, 1.0));
            assert_eq!(measured.values().count(), retained);
            let duplicate = format!("{merged}\n{provisional}");
            let refusal = Timings::parse(&duplicate, || {}).err().unwrap();
            assert!(refusal.contains("duplicate timing"), "{refusal}");
        }
        println!(
            "REPLAY_TIMINGS retained={retained} visits={visits} elapsed_us={}",
            start.elapsed().as_micros()
        );
    }
}

#[test]
#[should_panic(expected = "share hourly timing identity")]
fn replay_refuses_distinct_jobs_with_one_reading() {
    let repo = crate::tests::Repo::new();
    repo.write(
        "copied/duplicate.toml",
        "[[copy]]\ncheck = 'true # duplicate'\ngate = false\npaths = ['leaf']\n\
         [[copy]]\ncheck = 'true # duplicate'\nrequires = ['true']\ngate = false\npaths = ['leaf']\n",
    );
    let units = Units::load(repo.directory.path(), None).unwrap();
    check_replay(&units, "", CEILINGS);
}
