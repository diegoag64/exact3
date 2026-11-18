use crate::{
    lowering::{lower, Expr},
    plan::Plan,
};
use exact_kernel::StyleId;
use exact_plan::{BindingKind, NodesId};
use exact_runner::bridge;

/// Walk plan parents, crossing an arm through its region's parent.
pub(crate) fn folded(plan: &Plan, site: NodesId) -> Option<u32> {
    if plan.axes.is_empty() {
        return Some(0);
    }
    let mut parent = Some(site);
    let mut pins = Vec::new();
    while let Some(site) = parent {
        let node = plan.node(site);
        for binding in node.bindings.iter().map(|id| plan.binding(id)) {
            if binding.kind == BindingKind::Style && binding.id == StyleId::Mode as u16 {
                let body = lower(plan, binding.expr).ok()?;
                let Expr::Text(pin) = body.value else {
                    return None;
                };
                if !body.writes.is_empty() {
                    return None;
                }
                pins.push(pin);
            }
        }
        parent = node.parent;
        let mut arm = node.arm;
        while let (None, Some(id)) = (parent, arm) {
            let region = plan.region(plan.arm(id).region);
            (parent, arm) = (region.parent, region.arm);
        }
    }
    pins.iter()
        .rev()
        .try_fold(0, |base, pin| bridge::pinned(plan, pin, base))
}

pub(crate) fn with_tuple<T>(tuple: Option<u32>, apply: impl FnOnce() -> T) -> T {
    let previous = tuple.map(bridge::set_tuple);
    let result = apply();
    if let Some(previous) = previous {
        bridge::set_tuple(previous);
    }
    result
}
