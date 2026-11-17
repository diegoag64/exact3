//! Admission is longest first; exclusive resources and quiet rows bound overlap.
#[derive(Clone, Default, serde::Deserialize)]
pub(super) struct Job {
    pub command: String,
    pub seconds: f64,
    pub exclusive: Vec<String>,
    pub quiet: bool,
}

pub(super) fn next(jobs: &[Job], pending: &[usize], active: &[usize]) -> Option<usize> {
    let alone = |i: usize| jobs[i].quiet || jobs[i].exclusive.iter().any(|r| r == "checkout");
    if active.iter().any(|&i| alone(i)) {
        return None;
    }
    pending
        .iter()
        .copied()
        .filter(|&i| {
            (!alone(i) || active.is_empty())
                && active
                    .iter()
                    .all(|&j| !jobs[i].exclusive.iter().any(|r| jobs[j].exclusive.contains(r)))
        })
        .max_by(|&a, &b| jobs[a].seconds.total_cmp(&jobs[b].seconds).then_with(|| b.cmp(&a)))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn simulate(jobs: &[Job], workers: usize) -> Vec<(usize, f64, f64)> {
        let mut pending: Vec<_> = (0..jobs.len()).collect();
        let mut running: Vec<(usize, f64)> = vec![];
        let mut done = vec![];
        let mut now = 0.0_f64;
        while !pending.is_empty() || !running.is_empty() {
            while running.len() < workers {
                let active: Vec<_> = running.iter().map(|r| r.0).collect();
                let Some(i) = next(jobs, &pending, &active) else { break };
                pending.retain(|&p| p != i);
                let end = now + jobs[i].seconds;
                done.push((i, now, end));
                running.push((i, end));
            }
            now = running.iter().map(|r| r.1).min_by(f64::total_cmp).unwrap();
            running.retain(|r| r.1 > now);
        }
        done
    }
    fn accepts(jobs: &[Job], runs: &[(usize, f64, f64)], ceiling: f64) -> bool {
        let once = (0..jobs.len()).all(|i| runs.iter().filter(|r| r.0 == i).count() == 1);
        once && runs.iter().all(|&(i, start, end)| {
            end <= ceiling
                && end >= start
                && runs.iter().all(|&(j, other_start, other_end)| {
                    i == j
                        || start >= other_end
                        || other_start >= end
                        || (!jobs[i].quiet
                            && !jobs[j].quiet
                            && !jobs[i].exclusive.iter().any(|r| jobs[j].exclusive.contains(r)))
                })
        })
    }
    #[test]
    fn recorded_tier_meets_its_ceiling_and_refuses_serial_overlap_and_omission() {
        let jobs: Vec<Job> = serde_json::from_str(include_str!("recorded.json")).unwrap();
        assert_eq!(jobs.len(), 220);
        let runs = simulate(&jobs, 18);
        let ceiling = 4500.0;
        println!(
            "recorded makespan: {} s",
            runs.iter().map(|r| r.2).max_by(f64::total_cmp).unwrap()
        );
        assert!(accepts(&jobs, &runs, ceiling));
        assert!(!accepts(&jobs, &simulate(&jobs, 1), ceiling), "serial seed");
        assert!(!accepts(&jobs, &runs[1..], ceiling), "omitted seed");
        let mut duplicate = runs.clone();
        duplicate.push(runs[0]);
        assert!(!accepts(&jobs, &duplicate, ceiling), "duplicate seed");
        let mut quiet_jobs = jobs.clone();
        let i = runs
            .iter()
            .find(|&&(i, start, end)| {
                !jobs[i].quiet && runs.iter().any(|&(j, a, b)| i != j && start < b && a < end)
            })
            .unwrap()
            .0;
        quiet_jobs[i].quiet = true;
        assert!(!accepts(&quiet_jobs, &runs, ceiling), "quiet overlap seed");
        let mut overlap = runs.clone();
        for r in &mut overlap {
            r.1 = 0.0;
            r.2 = jobs[r.0].seconds;
        }
        assert!(!accepts(&jobs, &overlap, ceiling), "resource overlap seed");
    }
    #[test]
    fn quiet_rows_exclude_every_other_job() {
        let jobs = vec![
            Job { seconds: 3.0, quiet: true, ..Job::default() },
            Job { seconds: 2.0, ..Job::default() },
        ];
        assert!(accepts(&jobs, &simulate(&jobs, 2), 5.0));
        let mut checkout = jobs;
        checkout[0].quiet = false;
        checkout[0].exclusive.push("checkout".into());
        assert_eq!(simulate(&checkout, 2).iter().map(|r| r.2).max_by(f64::total_cmp), Some(5.0));
    }
}

#[cfg(test)]
mod platform_tests {
    use crate::{hourly, tests::Repo};

    #[test]
    fn real_shell_resources_quiet_failure_and_tree_writes_use_the_same_runner() {
        let repo = Repo::new();
        repo.write(
            "loop/tables/units.toml",
            r#"
[[unit]]
check = "mkdir -p target; mkdir target/held; sleep 0.03; rmdir target/held; exit 7"
gate = false
paths = ["leaf"]
exclusive = ["cache:held"]
[[unit]]
check = "mkdir -p target; mkdir target/held; sleep 0.03; rmdir target/held; touch target/completed"
gate = false
paths = ["leaf"]
exclusive = ["cache:held"]
quiet = true
[[unit]]
check = "mkdir -p target; mkdir target/held; sleep 0.03; rmdir target/held; touch target/completed"
gate = false
paths = ["leaf"]
exclusive = ["cache:second"]
[[unit]]
check = "test ! -d target/held"
gate = false
paths = ["leaf"]
quiet = true
"#,
        );
        repo.command(&["cargo", "fmt", "--all"]);
        repo.commit();
        let (record, _) = hourly::hourly(repo.directory.path(), repo.cache.path()).unwrap();
        assert!(repo.directory.path().join("target/completed").exists());
        assert_eq!(record.failed_count, 1, "{record:?}");
        let runs: Vec<_> =
            record.commands.iter().filter(|c| c.command.contains("target/held")).collect();
        assert_eq!(runs.len(), 3);
        assert_eq!(record.quiet_seconds, runs[1].seconds + runs[2].seconds);
        for a in &runs {
            for b in &runs {
                if a.command != b.command {
                    assert!(
                        a.start_offset_seconds + a.seconds <= b.start_offset_seconds
                            || b.start_offset_seconds + b.seconds <= a.start_offset_seconds
                    );
                }
            }
        }
        assert_eq!(
            record
                .commands
                .iter()
                .filter(|c| c.command.ends_with("touch target/completed"))
                .count(),
            1
        );
        assert_eq!(
            record
                .commands
                .iter()
                .find(|c| c.command.ends_with("touch target/completed"))
                .unwrap()
                .units
                .len(),
            2
        );
        assert!(record.processor_seconds > 0.0);
        assert!(record.quiet_seconds > 0.0);
        repo.write(
            "loop/tables/units.toml",
            r#"
[[unit]]
check = "echo changed >> leaf/src/lib.rs"
gate = false
paths = ["leaf"]
quiet = true
"#,
        );
        let (record, _) = hourly::hourly(repo.directory.path(), repo.cache.path()).unwrap();
        assert!(record.commands.iter().any(|c| c.status == "failed"
            && c.log_tail.as_deref().is_some_and(|s| s.contains("working-tree-changed"))));
    }
}

#[cfg(test)]
mod warm_tests {
    use crate::{hourly, tests::Repo};
    #[test]
    fn missing_processor_queries_are_refused() {
        assert!(hourly::worker_count(Err(std::io::Error::other("seeded query failure"))).is_err());
    }
    #[test]
    fn warm_builds_precede_checks_and_a_failed_warm_build_does_not_stop_them() {
        let repo = Repo::new();
        repo.write("leaf/Cargo.toml", "[package]\nname='leaf'\nversion='0.1.0'\nedition='2021'\n[[bin]]\nname='warm-tool'\npath='src/main.rs'\ntest=false\n");
        repo.write(
            "leaf/src/main.rs",
            "fn main() { std::fs::write(\"target/warm-observed\", \"ready\").unwrap(); }\n",
        );
        repo.write(
            "loop/tables/units.toml",
            r#"
[[unit]]
check = "cargo build --offline --workspace --bins --tests"
gate = false
paths = ["."]
quiet = true
warm = true
[[unit]]
check = "target/debug/warm-tool"
gate = false
paths = ["leaf"]
"#,
        );
        repo.command(&["cargo", "fmt", "--all"]);
        repo.commit();
        let (record, _) = hourly::hourly(repo.directory.path(), repo.cache.path()).unwrap();
        assert!(record.passed, "{record:?}");
        assert!(repo.directory.path().join("target/warm-observed").exists());
        let warm = record.commands.iter().find(|c| c.command.starts_with("cargo build")).unwrap();
        assert!(record
            .commands
            .iter()
            .filter(|c| c.command != warm.command)
            .all(|c| c.start_offset_seconds >= warm.start_offset_seconds + warm.seconds));
        repo.write(
            "loop/tables/units.toml",
            r#"
[[unit]]
check = "cargo build --offline --manifest-path absent/Cargo.toml"
gate = false
paths = ["."]
quiet = true
warm = true
[[unit]]
check = "touch target/continued"
gate = false
paths = ["leaf"]
"#,
        );
        let (record, _) = hourly::hourly(repo.directory.path(), repo.cache.path()).unwrap();
        assert_eq!(record.failed_count, 1, "{record:?}");
        assert!(record.not_started.is_empty());
        assert!(repo.directory.path().join("target/continued").exists());
    }
}
