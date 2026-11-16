//! Browser list rows remain in the document; only reached edge code ships.
use exact_kernel::{NodeType, PropId};
use exact_plan::{BindingKind, EventKind, Plan};
pub(crate) const RUNTIME: &str = include_str!("reach.js");
pub(crate) fn enabled(plan: &Plan) -> bool {
    plan.bindings
        .iter()
        .any(|b| b.kind == BindingKind::Prop && b.id == PropId::Virtualized as u16)
}
pub(crate) fn admit(plan: &Plan, site: usize) -> Result<(), String> {
    let node = plan.node(exact_plan::NodesId(site as u32));
    if !node
        .handlers
        .iter()
        .any(|h| plan.handler(h).event == EventKind::Reachend)
    {
        return Ok(());
    }
    let virtualized = node
        .bindings
        .iter()
        .map(|b| plan.binding(b))
        .any(|b| b.kind == BindingKind::Prop && b.id == PropId::Virtualized as u16);
    if node.node_type != NodeType::List as u8 || !virtualized {
        return Err("reachend needs list virtualized=true and its keyed rows".into());
    }
    Ok(())
}
