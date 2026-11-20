//! App resource calls that must settle before a Canvas uses their values.
use super::*;
use exact_plan::{Code, Opcode};
use exact_runner::vm::instructions;
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct Resources {
    drawers: BTreeMap<String, BTreeSet<String>>,
    resources: BTreeMap<String, Resource>,
    issued: u64,
    tickets: BTreeMap<Ticket, String>,
    pub(super) ready: BTreeSet<String>,
    #[cfg(test)]
    pub(super) seed_bypass: bool,
    #[cfg(test)]
    pub(super) reads: std::cell::Cell<usize>,
    #[cfg(test)]
    pub(super) seed_resource_reads: bool,
}

#[derive(Default)]
struct Resource {
    pending: usize,
    stamp: u64,
}

impl Resources {
    pub(super) fn new(plan: &Plan, drawers: &[&str]) -> Self {
        let mut out = Self::default();
        for surface in &plan.surfaces {
            let name = plan.str(surface.name);
            if !drawers.contains(&name) {
                continue;
            }
            let reads = resource_reads(
                plan,
                surface.args.iter().map(|id| plan.surface_arg(id).expr),
            );
            // Updates identify the drawer by name. Wait only for inputs common to its sites.
            out.drawers
                .entry(name.to_owned())
                .and_modify(|kept| kept.retain(|resource| reads.contains(resource)))
                .or_insert(reads);
        }
        out.resources.extend(
            out.drawers
                .values()
                .flatten()
                .map(|name| (name.clone(), Resource::default())),
        );
        out
    }

    #[cfg(test)]
    pub(super) fn tracks(&self, ticket: Ticket) -> bool {
        self.tickets.contains_key(&ticket)
    }

    pub(super) fn issued(&mut self, ticket: Ticket, target: &str) {
        if let Some(resource) = self.resources.get_mut(target) {
            self.issued = self
                .issued
                .checked_add(1)
                .expect("Canvas resource stamps exhausted");
            resource.pending += 1;
            resource.stamp = self.issued;
            self.tickets.insert(ticket, target.to_owned());
        }
    }

    pub(super) fn settled(&mut self, ticket: Ticket) {
        if let Some(name) = self.tickets.remove(&ticket) {
            let resource = self
                .resources
                .get_mut(&name)
                .expect("tracked Canvas resource");
            resource.pending -= 1;
            if resource.pending == 0 {
                self.ready.insert(name);
            }
        }
    }

    pub(super) fn status(&self, drawer: &str) -> (u64, Option<&str>) {
        let mut stamp = 0;
        let mut blocking = None;
        if let Some(names) = self.drawers.get(drawer) {
            let read = |name: &str| {
                #[cfg(test)]
                self.reads.update(|count| count + 1);
                &self.resources[name]
            };
            for name in names {
                let resource = read(name);
                stamp = stamp.max(resource.stamp);
                if resource.pending != 0 && blocking.is_none() {
                    blocking = Some(name.as_str());
                }
            }
            #[cfg(test)]
            if self.seed_resource_reads {
                for name in names {
                    std::hint::black_box(read(name));
                }
            }
        }
        #[cfg(test)]
        if self.seed_bypass {
            blocking = None;
        }
        (stamp, blocking)
    }
}

fn resource_reads(plan: &Plan, codes: impl Iterator<Item = Code>) -> BTreeSet<String> {
    let mut reads = BTreeSet::new();
    let mut observes_pending = BTreeSet::new();
    let mut derives = BTreeSet::new();
    let mut bodies: Vec<_> = codes.collect();
    while let Some(code) = bodies.pop() {
        for i in instructions(plan.code(code)).flatten() {
            let at = i.args[0] as usize;
            match i.op {
                Opcode::LoadDerive if derives.insert(at) => {
                    bodies.extend(plan.derives.get(at).map(|row| row.body));
                }
                Opcode::LoadResource => {
                    reads.insert(at);
                }
                Opcode::PendingResource | Opcode::CurrentResource => {
                    observes_pending.insert(at);
                }
                _ => {}
            }
        }
    }
    reads
        .difference(&observes_pending)
        .filter_map(|at| plan.resources.get(*at))
        .filter(|row| plan.resource_each(row).is_none())
        .map(|row| plan.str(row.name).to_owned())
        .collect()
}
