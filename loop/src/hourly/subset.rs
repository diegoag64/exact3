use super::{schedule::publisher_dependencies, Command, STORAGE_NAME};
use crate::units::{Platform, Units};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Deserialize, Serialize)]
pub struct Subset {
    pub units: Vec<String>,
    pub flags: Vec<String>,
}

impl Subset {
    pub(super) fn record_stem(&self, revision: &str) -> String {
        let digest = crate::tree::digest(self.units.iter().map(|unit| unit.as_bytes()));
        format!("{revision}-{}", &digest[..16])
    }
}

pub(crate) struct Selection {
    pub commands: Vec<Command>,
    pub subset: Option<Subset>,
    full_count: usize,
}

impl Selection {
    pub(crate) fn full(commands: Vec<Command>) -> Self {
        Self { full_count: commands.len(), commands, subset: None }
    }

    pub(super) fn label(&self) -> String {
        match self.subset {
            Some(_) => {
                format!("hourly subset ({} of {} commands)", self.commands.len(), self.full_count)
            }
            None => STORAGE_NAME.into(),
        }
    }

    pub(super) fn record_directory(&self) -> &'static str {
        if self.subset.is_some() {
            "hourly-subset"
        } else {
            STORAGE_NAME
        }
    }

    pub(crate) fn select(
        mut self,
        units: &Units,
        platform: Platform,
        only: &[String],
    ) -> Result<Self, String> {
        if only.is_empty() {
            return Ok(self);
        }

        let rows: BTreeMap<_, _> = units.units.iter().map(|u| (u.id.as_str(), u)).collect();
        let positions: BTreeMap<_, _> = self
            .commands
            .iter()
            .enumerate()
            .flat_map(|(i, c)| c.units.iter().map(move |id| (id.as_str(), i)))
            .collect();
        let host = platform_name(platform);
        let mut selected = BTreeSet::new();
        let mut errors = BTreeSet::new();
        for id in only.iter().flat_map(|ids| ids.split(',')) {
            let refusal = match rows.get(id) {
                None => "unknown unit".into(),
                Some(unit) if unit.gate() && unit.workspaces.shell_prepare.is_none() => {
                    "blocking unit (use scripts/gate)".into()
                }
                Some(unit) if !positions.contains_key(id) => {
                    format!("assigned to {}", platform_name(unit.hourly_host()))
                }
                Some(_) => {
                    selected.insert(id);
                    continue;
                }
            };
            errors.insert(format!("{id}: {refusal}"));
        }
        if !errors.is_empty() {
            let errors = errors.into_iter().collect::<Vec<_>>().join(", ");
            return Err(format!("hourly subset on {host} cannot select {errors}. Choose hourly units assigned to this host."));
        }

        let after = publisher_dependencies(self.commands.iter().map(|command| {
            // Grouping requires the same publisher and reader declarations on every unit.
            command.units.first().map(|id| rows[id.as_str()])
        }));
        let keep = closure(&after, selected.iter().map(|id| positions[id]), || {});
        let flags = only.iter().flat_map(|ids| ["--only".into(), ids.clone()]).collect();
        self.subset =
            Some(Subset { units: selected.into_iter().map(str::to_owned).collect(), flags });
        self.commands = self
            .commands
            .into_iter()
            .zip(keep)
            .filter_map(|(command, keep)| keep.then_some(command))
            .collect();
        Ok(self)
    }
}

fn platform_name(platform: Platform) -> &'static str {
    match platform {
        Platform::Linux => "linux",
        Platform::Macos => "macos",
    }
}

fn closure(
    after: &[Vec<usize>],
    selected: impl Iterator<Item = usize>,
    mut visit: impl FnMut(),
) -> Vec<bool> {
    let mut keep = vec![false; after.len()];
    let mut pending = Vec::new();
    for i in selected {
        visit();
        if !std::mem::replace(&mut keep[i], true) {
            pending.push(i);
        }
    }
    while let Some(i) = pending.pop() {
        visit();
        for &publisher in &after[i] {
            visit();
            if !std::mem::replace(&mut keep[publisher], true) {
                pending.push(publisher);
            }
        }
    }
    keep
}

#[cfg(test)]
mod tests {
    use super::closure;
    use std::time::Instant;

    #[test]
    fn closure_visits_only_requests_kept_commands_and_their_edges() {
        // After its command index is initialized, the walk may visit S starting
        // indices, K kept commands and E publisher links from those commands.
        const BOUND: usize = 2 + 2 + 1;
        for size in [4, 32] {
            let mut after = vec![vec![]; size];
            after[0].push(1);
            let run = |seed: bool| {
                let start = Instant::now();
                let mut visits = 0;
                let mut visit = || visits += 1;
                if seed {
                    for row in &after {
                        std::hint::black_box(row);
                        visit();
                    }
                }
                let keep = closure(&after, [0, 0].into_iter(), visit);
                assert_eq!(&keep[..2], &[true, true]);
                assert!(keep[2..].iter().all(|&kept| !kept));
                println!("{size} commands, {visits} visits in {:?}", start.elapsed());
                visits <= BOUND
            };
            assert!(run(false));
            assert!(!run(true), "accepted an extra scan over the full host list");
        }
    }
}
