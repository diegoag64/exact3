//! Development warning policy and sentences (LLP 1183.001 A10).
use crate::{sim::Sim, Tick};
use exact_game_store::At;

/// A mistake diagnosed at its source location.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WarningKind {
    Tie,
    ResourceWhole,
    HeldOnly,
    PresentOutside,
}

/// One source location, named once and counted on every occurrence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Warning {
    pub kind: WarningKind,
    pub at: At,
    pub name: &'static str,
    pub count: u64,
    pub text: String,
}

fn note(
    sites: &mut Vec<Warning>,
    kind: WarningKind,
    at: At,
    name: &'static str,
    text: impl FnOnce() -> String,
) {
    if let Some(site) = sites
        .iter_mut()
        .find(|w| (w.kind, w.at, w.name) == (kind, at, name))
    {
        site.count = site.count.saturating_add(1);
    } else {
        sites.push(Warning {
            kind,
            at,
            name,
            count: 1,
            text: text(),
        });
    }
}

impl Sim {
    /// Diagnosed sites, in first-observed order; warnings never refuse a tick.
    pub fn warnings(&self) -> Vec<Warning> {
        self.tools.warnings.clone()
    }
}

pub(crate) fn gather(sim: &mut Sim) {
    for (at, winner, other, key) in sim.world.store.work().ties() {
        note(&mut sim.tools.warnings, WarningKind::Tie, at, "", || {
            format!(
                "entities {} and {} both have the key {} in the reduction at {}, and the lower \
             index was taken. If the choice matters, extend the key so that it decides",
                winner, other, key, at
            )
        });
    }
}

pub(crate) fn after_tick(sim: &mut Sim, tick: Tick) {
    let world = &sim.world;
    sim.tools
        .streaks
        .resize(world.schema.resources.len(), false);
    for (slot, previous) in sim.tools.streaks.iter_mut().enumerate() {
        let written = world.resources.marked(slot, sim.tools.began);
        let consecutive = written && std::mem::replace(previous, written);
        if !written {
            *previous = false;
        }
        let Some(at) = world.resources.written_at(slot).filter(|_| consecutive) else {
            continue;
        };
        if world.resources.is_paged(slot) {
            continue;
        }
        let bytes = &mut sim.tools.resource_bytes;
        bytes.clear();
        world.resources.encode(slot, bytes);
        let size = bytes.as_bytes().len();
        if size > 64 * 1024 {
            let name = world.schema.resources[slot].name;
            note(
                &mut sim.tools.warnings,
                WarningKind::ResourceWhole,
                at,
                name,
                || {
                    format!(
                        "the resource `{name}` is {} KiB, and ticks {} and {} both wrote it, the \
                 second at {at}. It is hashed and copied whole. Use PagedVec or PagedMap \
                 and declare the resource with Registration::paged",
                        size / 1024,
                        tick.0 - 1,
                        tick.0
                    )
                },
            );
        }
    }
    for (player, action, at) in sim.input.held_only() {
        note(
            &mut sim.tools.warnings,
            WarningKind::HeldOnly,
            at,
            "",
            || {
                format!(
            "`held({action:?})` at {at} found the action up in tick {}, but player {} pressed \
             and released it between ticks. Read `pressed` to see a tap shorter than a tick",
            tick.0, player.0)
            },
        );
    }
}

pub(crate) fn after_present(sim: &mut Sim, report: &crate::PresentReport) {
    let tick = sim.world.tick();
    if let Some((name, read)) = report.outside_read {
        if sim
            .scopes
            .outside_tick
            .is_some_and(|previous| previous.0 + 1 == tick.0)
        {
            note(
                &mut sim.tools.warnings,
                WarningKind::PresentOutside,
                std::panic::Location::caller(),
                name,
                || {
                    format!("present reruns every scope on consecutive ticks after reading {name} {read:?}; read it inside the scopes that use it")
                },
            );
        }
        sim.scopes.outside_tick = Some(tick);
    }
}
