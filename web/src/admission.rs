use exact_diag::Diagnostic;
use exact_plan::Plan;
use std::path::Path;

use crate::{
    diagnostic::{refusal, STATIC},
    provenance,
};

enum Source<'a> {
    Node(usize),
    Declaration(&'a str),
}

pub(crate) fn admit(
    plan: &Plan,
    map: &contract::SourceMap,
    app: &Path,
) -> Result<(), Box<Diagnostic>> {
    let handler = plan.nodes.iter().position(|n| !n.handlers.is_empty());
    let slot = plan
        .slots
        .iter()
        .enumerate()
        .find(|(i, _)| plan.router != Some(exact_plan::SlotsId(*i as u32)))
        .map(|(_, s)| Source::Declaration(plan.str(s.name)));
    // Retain the requirement's own site; tables without source sites keep no range.
    let requirements = [
        (
            !plan.handlers.is_empty(),
            "an event handler",
            handler.map(Source::Node),
        ),
        (slot.is_some(), "mutable or browser-kept state", slot),
        (
            !plan.resources.is_empty(),
            "a resource answer or refresh",
            plan.resources
                .first()
                .map(|r| Source::Declaration(plan.str(r.name))),
        ),
        (!plan.timers.is_empty(), "a timer", None),
        (!plan.sequences.is_empty(), "a sequence clock", None),
        (!plan.module_events.is_empty(), "a module event", None),
        (
            !plan.surfaces.is_empty(),
            "a drawing surface",
            plan.nodes
                .iter()
                .position(|n| n.surface == Some(exact_plan::SurfacesId(0)))
                .map(Source::Node),
        ),
        (
            !plan.looks.is_empty(),
            "an interactive look",
            plan.looks.first().map(|l| Source::Node(l.node.0 as usize)),
        ),
        (!plan.faces.is_empty(), "an external font", None),
        (!plan.keyframes.is_empty(), "an animation", None),
    ];
    for (needed, requirement, source) in requirements {
        if needed {
            return Err(reject(requirement, source, map, app).into());
        }
    }
    crate::url_inputs::admit(plan, map, app)
}

fn reject(
    requirement: &str,
    source: Option<Source<'_>>,
    map: &contract::SourceMap,
    app: &Path,
) -> Diagnostic {
    let (owner, range) = match source {
        Some(Source::Node(node)) => (
            format!("Node {node}"),
            provenance::range(map, node, app).map(Some),
        ),
        Some(Source::Declaration(name)) => (
            format!("Declaration {name}"),
            provenance::declared(map, name, app),
        ),
        None => ("Plan".into(), Ok(None)),
    };
    let mut d = refusal(STATIC, format!("{owner} needs {requirement}"),
        "Remove the named requirement, or build this route with an emitter that supports active regions")
        .expected("A route whose complete state settles at build time")
        .actual(requirement);
    match range {
        Ok(range) => d.range = range,
        Err(e) => d.message.push_str(&format!("; {e}")),
    }
    d
}
