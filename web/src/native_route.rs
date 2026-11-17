//! A native document is proved from a cold runner, including navigation effects.
use crate::plan::Plan;
use exact_kernel::{PropId, ViewId};
use exact_plan::{EventKind, RenderPolicy};
use exact_runner::{Event, Runner};
use std::collections::BTreeSet;
fn visible(runner: &Runner<()>) -> Vec<ViewId> {
    let mut pending = runner.kernel().roots().to_vec();
    let mut out = vec![];
    while let Some(id) = pending.pop() {
        if runner.inactive(id) {
            continue;
        }
        if let Some(node) = runner.kernel().node(id) {
            pending.extend(node.child_nodes().map(|n| n.id));
            out.push(id);
        }
    }
    out
}
pub(crate) fn prove(plan: &Plan, url: &str) -> bool {
    if plan.router.is_none()
        || !plan.resources.is_empty()
        || !plan.mutations.is_empty()
        || plan.slots.iter().any(|s| s.owner.is_some() || s.persist)
    {
        return false;
    }
    let table = exact_route::Table {
        routes: plan
            .routes
            .iter()
            .map(|r| exact_route::Route {
                name: plan.str(r.name).into(),
                pattern: plan.str(r.pattern).into(),
                parent: r.parent.map(|p| p.0 as usize),
                tab: r.tab,
                notfound: r.notfound,
            })
            .collect(),
    };
    let Some(selected) = table.matches(url) else {
        return false;
    };
    if !plan.routes.iter().any(|r| {
        plan.str(r.name) == selected.name
            && r.render == RenderPolicy::Build
            && !plan.str(r.pattern).contains(':')
    }) {
        return false;
    }
    let Ok(runner) = crate::projection::boot(exact_plan::Plan::clone(plan), url) else {
        return false;
    };
    if runner.timer_due_ms().is_some() || runner.has_pending() {
        return false;
    }
    let (mut owners, mut targets) = (BTreeSet::new(), BTreeSet::new());
    for id in visible(&runner) {
        let Some((site, _)) = runner.site_of(id) else {
            return false;
        };
        let row = plan.node(site);
        let node = runner.kernel().node(id).unwrap();
        for binding in row.bindings.iter().map(|b| plan.binding(b)) {
            if crate::active::reads_state(plan, binding.expr)
                || crate::url_inputs::reads(plan, binding.expr, false).is_some()
            {
                return false;
            }
        }
        for handler in row.handlers.iter().map(|h| plan.handler(h)) {
            if handler.event == EventKind::Navigate {
                owners.insert(site.0);
            } else if !crate::snapshot::navigation(
                plan,
                site,
                node.props.str(PropId::Href).is_some(),
            ) {
                return false;
            }
        }
        if let Some(href) = node.props.str(PropId::Href) {
            let target = href.split('#').next().unwrap();
            if target.starts_with('/') && !target.starts_with("//") && target != url {
                targets.insert(target.to_string());
            }
        }
    }
    let initial = plan
        .slots
        .iter()
        .enumerate()
        .filter(|(i, _)| plan.router != Some(exact_plan::SlotsId(*i as u32)))
        .map(|(_, s)| (plan.str(s.name), runner.slot(plan.str(s.name)).cloned()))
        .collect::<Vec<_>>();
    drop(runner);
    for owner in owners {
        for target in &targets {
            let Ok(mut runner) = crate::projection::boot(exact_plan::Plan::clone(plan), url) else {
                return false;
            };
            let Some(id) = visible(&runner)
                .into_iter()
                .find(|id| runner.site_of(*id).is_some_and(|(s, _)| s.0 == owner))
            else {
                return false;
            };
            let event = Event::Navigate(target.clone());
            if runner.dispatch(id, event).is_err()
                || !runner.take_requests().is_empty()
                || !runner.take_commands().is_empty()
                || !runner.take_store_writes().is_empty()
            {
                return false;
            }
            if initial
                .iter()
                .any(|(name, value)| runner.slot(name) != value.as_ref())
            {
                return false;
            }
        }
    }
    true
}
