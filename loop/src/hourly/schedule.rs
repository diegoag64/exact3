//! Admission is longest first; exclusive resources and quiet rows bound overlap.
#[derive(Clone, serde::Deserialize)]
pub(super) struct Job {
    pub command: String,
    pub seconds: f64,
    #[serde(default)]
    pub exclusive: Vec<String>,
    #[serde(default)]
    pub quiet: bool,
    #[serde(default)]
    pub reads: Vec<String>,
    #[serde(skip)]
    pub after: Vec<usize>,
    #[serde(skip)]
    pub publishes: bool,
    #[serde(skip, default = "one_simulator")]
    pub simulator_slots: usize,
    #[serde(default = "default_simulators")]
    pub simulator_limit: usize,
}

impl Default for Job {
    fn default() -> Self {
        Self {
            command: String::new(),
            seconds: 0.0,
            exclusive: vec![],
            reads: vec![],
            after: vec![],
            publishes: false,
            simulator_slots: one_simulator(),
            quiet: false,
            simulator_limit: default_simulators(),
        }
    }
}
pub(crate) fn default_simulators() -> usize {
    2
}

fn one_simulator() -> usize {
    1
}

#[cfg(test)]
pub(super) fn next(jobs: &[Job], pending: &[usize], active: &[usize]) -> Option<usize> {
    next_counted(jobs, pending, active, false, || {})
}
pub(super) fn next_counted(
    jobs: &[Job],
    pending: &[usize],
    active: &[usize],
    _seed_excess: bool,
    mut visit: impl FnMut(),
) -> Option<usize> {
    let alone = |i: usize| jobs[i].quiet || jobs[i].exclusive.iter().any(|r| r == "checkout");
    if active.iter().any(|&i| alone(i)) {
        return None;
    }
    pending
        .iter()
        .copied()
        .filter(|&i| {
            visit();
            #[cfg(debug_assertions)]
            if _seed_excess {
                for _ in 0..100 {
                    for job in jobs {
                        std::hint::black_box(job);
                        visit();
                    }
                }
            }
            (!alone(i) || active.is_empty())
                && active.iter().all(|&j| {
                    !jobs[i].exclusive.iter().any(|r| jobs[j].reads.contains(r))
                        && !jobs[j].exclusive.iter().any(|r| jobs[i].reads.contains(r))
                })
                && jobs[i].exclusive.iter().all(|r| {
                    let holders = active.iter().filter(|&&j| jobs[j].exclusive.contains(r));
                    if r == "simulator" {
                        jobs[i].simulator_slots
                            + holders.map(|&j| jobs[j].simulator_slots).sum::<usize>()
                            <= jobs[i].simulator_limit
                    } else {
                        holders.count() == 0
                    }
                })
        })
        .max_by(|&a, &b| {
            jobs[a]
                .publishes
                .cmp(&jobs[b].publishes)
                .then_with(|| jobs[a].seconds.total_cmp(&jobs[b].seconds))
                .then_with(|| b.cmp(&a))
        })
}

#[cfg(test)]
#[path = "schedule_tests.rs"]
pub(crate) mod checks;
