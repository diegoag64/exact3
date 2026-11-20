use super::{values::Remedy, Bound, Input, Pass, Site, SiteBound, Visits};
use crate::{LowerError, Sites};
use contract_syntax::Span;
use contract_types::Checked;
use exact_plan::Plan;
use std::collections::HashMap;

/// Format diagnostics for an admitted plan that has no source map.
pub fn plan_warnings(plan: &Plan) -> Vec<LowerError> {
    let mut warnings = Vec::new();
    append_for(plan, None, None, &mut warnings);
    warnings
}

pub(crate) fn append(
    result: &Result<(Plan, Option<Sites>), Vec<LowerError>>,
    checked: &Checked<'_>,
    warnings: &mut Vec<LowerError>,
) {
    if let Ok((plan, mapped)) = result {
        append_for(plan, Some(checked), mapped.as_ref(), warnings);
    }
}

fn append_for(
    plan: &Plan,
    checked: Option<&Checked<'_>>,
    mapped: Option<&Sites>,
    warnings: &mut Vec<LowerError>,
) {
    let (estimates, mut visits) = Pass::new(plan).run();
    format_for(
        plan,
        checked,
        mapped,
        estimates,
        warnings,
        &mut visits,
        #[cfg(test)]
        super::tests::Seed::None,
    );
}

pub(super) fn format_for(
    plan: &Plan,
    checked: Option<&Checked<'_>>,
    mapped: Option<&Sites>,
    estimates: Vec<SiteBound>,
    warnings: &mut Vec<LowerError>,
    visits: &mut Visits,
    #[cfg(test)] seed: super::tests::Seed,
) {
    let mut input_names = HashMap::new();
    let mut cause_names = HashMap::new();
    for estimate in estimates {
        visits.count(1);
        if estimate.holds_for_all_admitted_values() {
            continue;
        }
        let (site, span) = name(plan, checked, mapped, estimate.site);
        let mut message = match estimate.steps {
            Bound::AtMost(u64::MAX) => format!(
                "The upper bound for {site} exceeds 65,536 list steps."
            ),
            Bound::AtMost(n) => format!(
                "{site} has an upper bound of {n} list steps in one evaluation. The limit is 65,536."
            ),
            Bound::FromInput(input) => format!(
                "{} can change the list-step work in {site}. The compiler cannot establish that it stays within 65,536 steps.",
                input_name(plan, input, &mut input_names, visits)
            ),
            Bound::FromInputs(inputs) => {
                let root = inputs.root();
                #[cfg(test)]
                if matches!(seed, super::tests::Seed::ReformatNames) {
                    cause_names.remove(&root);
                }
                let names = cause_names.entry(root).or_insert_with(|| {
                    let mut names = String::new();
                    for input in inputs.values_counted(visits) {
                        if !names.is_empty() {
                            names.push_str(", ");
                        }
                        names.push_str(input_name(plan, input, &mut input_names, visits));
                    }
                    visits.count(names.len());
                    names
                });
                format!(
                    "Work in {site} depends on these inputs ({names}). The compiler cannot establish that it stays within 65,536 list steps."
                )
            }
        };
        for (remedy, suggestion) in [
            (
                Remedy::List,
                " Declare a list maximum such as `Item[64]`, or cap a use with `items.slice(0, 1)`.",
            ),
            (
                Remedy::Range,
                " Cap a range count with `range(min(count, 1))`.",
            ),
            (
                Remedy::Split,
                " Cap text before splitting with `text.slice(0, 1).split(separator)`.",
            ),
        ] {
            if estimate.remedies.contains(remedy) {
                message.push_str(suggestion);
            }
        }
        if estimate.remedies == Default::default() {
            message.push_str(" Use a bounded input before starting the iteration.");
        }
        visits.count(message.len());
        warnings.push(LowerError {
            id: "lower-termination-bound",
            span,
            message,
        });
    }
}

fn input_name<'a>(
    plan: &Plan,
    input: Input,
    names: &'a mut HashMap<Input, String>,
    visits: &mut Visits,
) -> &'a str {
    names.entry(input).or_insert_with(|| {
        let text = format_input(plan, input);
        visits.count(1 + text.len());
        text
    })
}

fn name(
    plan: &Plan,
    checked: Option<&Checked<'_>>,
    mapped: Option<&Sites>,
    site: Site,
) -> (String, Span) {
    let root = checked.map(|c| &c.expanded.root);
    let (name, span) = match site {
        Site::Action(id) => (
            format!("action `{}`", plan.str(plan.action(id).name)),
            root.and_then(|r| r.actions.get(id.0 as usize))
                .map(|a| a.span),
        ),
        Site::Derive(id) => (
            format!("derive `{}`", plan.str(plan.derive(id).name)),
            mapped
                .and_then(|m| m.derives.get(id.0 as usize).map(|d| d.span))
                .or_else(|| {
                    root.and_then(|r| r.derives.get(id.0 as usize))
                        .map(|d| d.span)
                }),
        ),
        Site::State(id) => (
            format!("initializer of state `{}`", plan.str(plan.slot(id).name)),
            mapped
                .and_then(|m| m.slots.get(id.0 as usize).map(|s| s.span))
                .or_else(|| {
                    root.and_then(|r| r.states.get(id.0 as usize))
                        .map(|s| s.span)
                }),
        ),
        Site::Handler(node, id) => (
            format!(
                "handler `{}` on node {}",
                plan.handler(id).event.name(),
                node.0
            ),
            mapped.and_then(|m| m.nodes.get(node.0 as usize).map(|n| n.span)),
        ),
        Site::Timer(id) => (format!("timer `{}`", plan.str(plan.timer(id).name)), None),
        Site::Sequence(id) => (
            format!("sequence `{}`", plan.str(plan.sequence(id).name)),
            None,
        ),
        Site::Resource(id) => (
            format!("resource `{}`", plan.str(plan.resource(id).name)),
            mapped
                .and_then(|m| m.resources.get(id.0 as usize).map(|r| r.span))
                .or_else(|| {
                    root.and_then(|r| r.resources.get(id.0 as usize))
                        .map(|r| r.span)
                }),
        ),
        Site::RenderRegion(id) => (
            format!("render region {}", id.0),
            mapped.and_then(|m| m.region_spans.get(id.0 as usize).map(|s| s.0)),
        ),
        Site::RenderNode(id) => (
            format!("render node {}", id.0),
            mapped.and_then(|m| m.nodes.get(id.0 as usize).map(|n| n.span)),
        ),
    };
    let name = if plan.snapshot_entry.is_empty() {
        name
    } else {
        format!("{name} in entry `{}`", plan.snapshot_entry)
    };
    (
        name,
        span.or_else(|| root.map(|r| r.span)).unwrap_or_default(),
    )
}

fn format_input(plan: &Plan, input: Input) -> String {
    match input {
        Input::Reply(id) => format!("The reply to `{}`", plan.str(plan.resource(id).name)),
        Input::Mutation(id) => format!(
            "The mutation reply to `{}`",
            plan.str(plan.mutation(id).name)
        ),
        Input::Slot(id) => format!("State `{}`", plan.str(plan.slot(id).name)),
        Input::Snapshot(id) => format!("Snapshot input `{}`", plan.str(plan.slot(id).name)),
        Input::PersistedState(id) => format!("Restored state `{}`", plan.str(plan.slot(id).name)),
        Input::CarriedState(id) => format!("Carried state `{}`", plan.str(plan.slot(id).name)),
        Input::LateState(id) => format!("Late state `{}`", plan.str(plan.slot(id).name)),
        Input::Locale(id) => format!("The host locale `{}`", plan.str(plan.slot(id).name)),
        Input::Parameter(id, index) => {
            let row = plan.action(id);
            let action = plan.str(row.name);
            match row.params.iter().nth(usize::from(index)) {
                Some(param) => format!(
                    "Input `{}` to action `{action}`",
                    plan.str(plan.param(param).name)
                ),
                None => format!("Input {} to action `{action}`", u32::from(index) + 1),
            }
        }
        Input::Route => "The URL or navigation state".into(),
        Input::RouteParameter(Some(key)) => format!("The route parameter `{}`", plan.str(key)),
        Input::RouteParameter(None) => "A route parameter".into(),
        Input::Query(Some(key)) => format!("The URL query parameter `{}`", plan.str(key)),
        Input::Query(None) => "The URL query".into(),
        Input::Clock => "The clock".into(),
        Input::Geometry => "The presented view's geometry".into(),
        Input::SharedFiles => "Files shared with the app".into(),
        Input::Row(Some(region)) => format!("The item or index from render region {}", region.0),
        Input::Row(None) => "The enclosing render row's item or index".into(),
        Input::PlanValue => "A value computed by the plan".into(),
    }
}
