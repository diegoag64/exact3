//! Runs, judges and publishes one complete presentation.
use super::*;

/// Runs a game's `present` over a look store and its scopes.
pub(crate) fn present(
    read: Read,
    looks: &mut Looks,
    scopes: &mut Scopes,
    settings: &Settings,
    call: impl FnOnce(&Read, &mut Present, &Settings),
    proof_breaks: Option<Vec<Entity>>,
) -> PresentReport {
    if scopes.pending_cleanup {
        scopes.cleanup(looks);
    }
    let w = read.world;
    let work = w.store.work().clone();
    let probes = work.counters();
    let searches = looks.searches();
    let reset_sequence = scopes.stale || !scopes.sequence_published;
    #[cfg(all(test, debug_assertions))]
    let reset_sequence = reset_sequence && scopes.sequence_seed != 4;
    if reset_sequence {
        scopes.sequence_published = false;
        scopes.groups.clear();
        scopes.staging.clear();
    }
    let outside = scopes
        .outside
        .other
        .iter()
        .copied()
        .enumerate()
        .find(|(n, dep)| {
            scopes.count(|c| c.visited += 1);
            match *dep {
                Dep::Row(c, i) => w.store.column_row_marked(c, i, scopes.since),
                Dep::Column(c) => w.store.column_any_marked(c, scopes.since),
                Dep::Resource(c) => w.resources.marked(c, scopes.since),
                #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
                Dep::Look(row, key) => scopes.look_changed.contains(&(row, key)),
                Dep::Life(i) => w.store.life_marked(Some(i), scopes.since),
                Dep::Lives => w.store.life_marked(None, scopes.since),
                Dep::Epoch(i) => {
                    read.epochs.at.get(i as usize).copied().unwrap_or(0)
                        != scopes.outside_epochs[*n]
                }
                Dep::Tick => scopes.tick != w.tick(),
                Dep::Before(_) => false,
                Dep::Revision => scopes.since != w.store.revision(),
                Dep::Reset => read.epochs.started != scopes.reset,
            }
        })
        .map(|(_, dep)| dep)
        .or_else(|| {
            scopes
                .wake
                .and_then(|wake| wake(scopes, &read, None, &mut Vec::new()))
        });
    scopes.epoch += 1;
    scopes.active.clear();
    scopes.drops = false;
    let all = (scopes.unfinished && !work.fault(Fault::PresentKeepsLooks))
        || outside.is_some()
        || scopes.stale
        || w.tick() < scopes.tick
        || (scopes.settings != Some(*settings) && !scopes.fault(PresentFault::MissSettings))
        || work.fault(Fault::RerunEveryScope);
    scopes.unfinished = true;
    let mut outside_reads = if scopes.fault(PresentFault::ClearOutsideReads) {
        std::mem::take(&mut scopes.outside)
    } else {
        std::mem::take(&mut scopes.outside_staging)
    };
    outside_reads.clear();
    let recorder = Recorder {
        world: w,
        wake: std::cell::Cell::new(scopes.wake),
        active: Default::default(),
        owner: Default::default(),
        reads: Default::default(),
        outside: std::cell::RefCell::new(outside_reads),
        aborted: Default::default(),
        #[cfg(debug_assertions)]
        faults: scopes.faults.get(),
    };
    let read = Read {
        recorder: Some(&recorder),
        ..read
    };
    let fixed = scopes.sequence_published && !scopes.stale;
    #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
    let rows = scopes.look_rows.clone();
    let mut p = Present {
        #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
        bake: scopes.bake,
        #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
        look_rows: rows.as_deref(),
        read,
        looks,
        scopes,
        all,
        work,
        proof_breaks,
        turn: 0,
        fixed,
        report: PresentReport {
            outside_changed: outside.is_some(),
            #[cfg(debug_assertions)]
            outside_read: outside.map(|d| {
                (
                    match d {
                        Dep::Row(c, _) | Dep::Column(c) => w.schema.columns[c].name,
                        Dep::Resource(c) => w.schema.resources[c].name,
                        _ => "world lifecycle",
                    },
                    d,
                )
            }),
            ..PresentReport::default()
        },
    };
    if !all && p.scopes.fault(PresentFault::GatherUnscoped) {
        let mut targets = Vec::new();
        for slot in 0..w.store.columns().len() {
            targets.extend(
                w.store
                    .column_marked(slot, p.scopes.since.0)
                    .map(|(i, _)| i),
            );
        }
        p.order(&mut targets);
        p.scopes.count(|c| c.gathered += targets.len() as u64);
    }
    let read_only = w.store.read_only();
    call(&read, &mut p, settings);
    drop(read_only);
    if recorder.aborted.get() && !p.scopes.fault(PresentFault::CatchClearsAbort) {
        return p.report;
    }
    if p.turn < p.scopes.groups.len() {
        #[cfg(all(test, debug_assertions))]
        if p.scopes.sequence_seed == 3 {
            p.judge_publish();
        }
        p.sequence_mismatch(p.scopes.groups[p.turn].at);
    }
    p.scopes.outside_epoch_staging.clear();
    p.scopes
        .outside_epoch_staging
        .extend(recorder.outside.borrow().other.iter().map(|dep| match dep {
            Dep::Epoch(i) => read.epochs.at.get(*i as usize).copied().unwrap_or(0),
            _ => 0,
        }));
    p.judge_publish();
    p.scopes.sequence_published = true;
    let after = p.work.counters();
    p.scopes.count(|c| {
        let add = |value: u64, delta, fault| {
            if p.scopes.fault(fault) {
                value + delta
            } else {
                value.saturating_add(delta)
            }
        };
        c.lookups = add(
            c.lookups,
            p.looks.searches() - searches,
            PresentFault::CheckedLookups,
        );
        c.page_probes = add(
            c.page_probes,
            after.mark_pages_probed() - probes.mark_pages_probed(),
            PresentFault::CheckedPageProbes,
        );
        c.row_probes = add(
            c.row_probes,
            after.row_marks_probed() - probes.row_marks_probed(),
            PresentFault::CheckedRowProbes,
        );
    });
    let report = p.report;
    scopes.unfinished = false;
    #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
    scopes.look_changed.clear();
    scopes.outside_staging = std::mem::replace(&mut scopes.outside, recorder.outside.take());
    std::mem::swap(
        &mut scopes.outside_epochs,
        &mut scopes.outside_epoch_staging,
    );
    scopes.since = w.store.revision();
    scopes.tick = w.tick();
    scopes.wake = recorder.wake.get();
    scopes.reset = read.epochs.started;
    scopes.settings = Some(*settings);
    scopes.stale = false;
    scopes.active.reverse();
    scopes.pending_cleanup = true;
    if !scopes.fault(PresentFault::RetainDeclarations) {
        scopes.outside_staging.clear();
        scopes
            .outside_staging
            .contract(scopes.outside.own.len(), scopes.outside.other.len());
        scopes
            .outside
            .contract(scopes.outside.own.len(), scopes.outside.other.len());
        scopes.outside_epoch_staging.clear();
        contract(
            &mut scopes.outside_epoch_staging,
            scopes.outside_epochs.len(),
        );
        contract(&mut scopes.outside_epochs, scopes.outside.other.len());
    }
    scopes.cleanup(looks);
    if !scopes.fault(PresentFault::RetainStorage) {
        let mut reserve = scopes.groups.iter().map(|g| g.scopes.pages.len()).sum();
        for g in &mut scopes.groups {
            reserve = g.scopes.compact(reserve);
        }
        let groups = &mut scopes.groups;
        scopes.staging.compact(
            |run| run.live,
            |slot, run| {
                groups[run.scope.0 as usize].scope_mut(run.scope.1).stage = slot;
            },
        );
        if scopes.targets.capacity() > 4 * scopes.staging.len().max(1) {
            scopes.sort = Default::default();
        }
        contract(&mut scopes.targets, scopes.staging.len());
        contract(&mut scopes.active, scopes.staging.len());
    }
    report
}
