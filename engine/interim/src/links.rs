use super::*;
use exact_kernel::NodeType::{Canvas, List};
use exact_plan::{Opcode, Stdlib};
use Stdlib::*;
pub(super) fn check(p: &Plan, links: Links) -> Result<(), String> {
    let node = |kind| p.nodes.iter().any(|n| n.node_type == kind as u8);
    let mut missing = vec![];
    let mut need = |name, required: bool, linked: bool| {
        if required && !linked && !missing.contains(&name) {
            missing.push(name);
        }
    };
    need("router", p.router.is_some(), links.router.is_some());
    need("lists", node(List), links.lists.is_some());
    need("canvas", node(Canvas), links.canvas.is_some());
    need("format", p.format.is_some(), links.format.is_some());
    let animated = !p.keyframes.is_empty();
    need("keyframes", animated, links.keyframes.is_some());
    let surface = p
        .resources
        .iter()
        .any(|r| p.str(r.source) == "exactSurface");
    need("surface", surface, links.surface_answer.is_some());
    p.each_code(&mut |c| {
        for i in exact_runner::vm::instructions(p.code(c)).flatten() {
            if i.op != Opcode::Call {
                continue;
            }
            let needed = match Stdlib::from_wire(i.args[0] as u8) {
                Some(
                    FormatTime | FormatDate | FormatNumber | ToFixed | FormatDecimal | FormatDay,
                ) => Some(("format", links.format.is_some())),
                Some(
                    Frame | Measure | RangeFrame | ElementFromPoint | ElementsFromPoint
                    | QuerySelectorAll,
                ) => Some(("geometry", links.geometry.is_some())),
                _ => None,
            };
            if let Some((name, linked)) = needed {
                need(name, true, linked);
            }
        }
    });
    if missing.is_empty() {
        return Ok(());
    }
    Err(format!(
        "missing links: {}; supply these capability links",
        missing.join(", ")
    ))
}
