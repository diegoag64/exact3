#[path = "clock.rs"]
pub(crate) mod clock;

use crate::plan::Plan;
use exact_diag::Diagnostic;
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
    snapshot: bool,
    shadow_candidate: bool,
    census: &mut crate::census::Census,
) -> Result<(), Box<Diagnostic>> {
    if let Err((name, why)) =
        crate::resource::sources::viewport_admit(plan, census.fragment.is_some())
    {
        let mut diagnostic = reject(&why, Some(Source::Declaration(plan.str(name))), map, app);
        diagnostic.message = why;
        return Err(diagnostic.into());
    }
    let live = crate::resource::live(plan, snapshot);
    if !live && (snapshot || !shadow_candidate) {
        admit_static(plan, map, app, census)?;
    }
    let unsupported_surface = plan.nodes.iter().position(|n| {
        n.surface.is_some()
            && ((snapshot || census.fragment.is_some()) || !plan.facts.drawings.admits(plan, &n))
    });
    let requirements = [
        (
            (snapshot || census.fragment.is_some()) && crate::commands::selected(plan).scheme,
            "setScheme on a live standalone document",
            None,
        ),
        (
            live && plan.resources.iter().any(|r| {
                !crate::resource::sources::platform(plan, r)
                    && !plan.fetches.iter().any(|f| {
                        plan.str(plan.sources[f.source.0 as usize].name) == plan.str(r.source)
                    })
            }),
            "a resource answer or refresh",
            plan.resources
                .first()
                .map(|r| Source::Declaration(plan.str(r.name))),
        ),
        (
            clock::requirement(plan, snapshot).is_some(),
            clock::requirement(plan, snapshot).unwrap_or("a timer"),
            None,
        ),
        (!plan.sequences.is_empty(), "a sequence clock", None),
        (!plan.module_events.is_empty(), "a module event", None),
        (
            unsupported_surface.is_some(),
            "a drawing surface",
            unsupported_surface.map(Source::Node),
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
            let d = reject(requirement, source, map, app);
            census
                .refusals
                .insert(("plan:requirement".into(), d.message.clone()), d);
        }
    }
    if crate::routes::enabled(plan) && !snapshot {
        crate::routes::admit(plan)
    } else {
        crate::url_inputs::admit(plan, map, app, snapshot)
    }
}

pub(crate) fn admit_static(
    plan: &Plan,
    map: &contract::SourceMap,
    app: &Path,
    census: &mut crate::census::Census,
) -> Result<(), Box<Diagnostic>> {
    for (site, node) in plan.nodes.iter().enumerate() {
        let active = !node.handlers.is_empty()
            || node.bindings.iter().map(|id| plan.binding(id)).any(|b| {
                !crate::projection::props::native_focus_hint(&b)
                    && crate::active::reads_state(plan, b.expr)
            });
        if active && repeated(plan, node.parent, node.arm) {
            let d = refusal(
                crate::diagnostic::REPEATED,
                format!("Node {site} is an active site inside a repeated region"),
                "Move the active site outside the loop, or add per-instance active lowering",
            )
            .range(provenance::range(map, site, app).map_err(|e| reject(&e, None, map, app))?);
            census
                .refusals
                .insert((format!("node:{site}"), d.message.clone()), d);
        }
    }
    for region in &plan.regions {
        if [region.subject, region.key]
            .iter()
            .any(|code| crate::active::reads_state(plan, *code))
        {
            let d = reject("mutable region structure", None, map, app);
            census
                .refusals
                .insert(("plan:region".into(), d.message.clone()), d);
        }
    }
    for resource in &plan.resources {
        if crate::active::resource_inputs(plan, resource)
            .any(|code| crate::active::depends(plan, code))
        {
            let d = reject(
                "a resource with writable inputs",
                Some(Source::Declaration(plan.str(resource.name))),
                map,
                app,
            );
            census
                .refusals
                .insert(("plan:resource".into(), d.message.clone()), d);
        }
    }
    Ok(())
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

// A loop may enclose ordinary nodes and conditional regions before the active site.
pub(crate) fn repeated(
    plan: &Plan,
    parent: Option<exact_plan::NodesId>,
    arm: Option<exact_plan::ArmsId>,
) -> bool {
    parent.is_some_and(|id| {
        let node = plan.node(id);
        repeated(plan, node.parent, node.arm)
    }) || arm.is_some_and(|id| {
        let region = &plan.regions[plan.arms[id.0 as usize].region.0 as usize];
        region.kind == exact_plan::RegionKind::Each || repeated(plan, region.parent, region.arm)
    })
}
