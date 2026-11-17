//! Supplemental value guards over plan sites, including unmounted arms.
use crate::{active, admission, expr, lowering, plan::Plan, projection, resource, routes};
use exact_kernel::{NodeType, PropId};
use exact_plan::{BindingKind, Code};
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Finding {
    pub rule: &'static str,
    pub site: String,
    pub class: String,
}

/// The audit calls the emitter's validators independently. An error at one
/// owner does not prevent any other owner or any other rule from being read.
pub fn plan(p: &exact_plan::Plan, snapshot: bool) -> Vec<Finding> {
    let p = &Plan::new(p);
    let mut out = BTreeSet::new();
    let mut record = |rule: &'static str, site: String, result: Result<(), String>| {
        if let Err(class) = result {
            out.insert(Finding { rule, site, class });
        }
    };
    let live = resource::live(p, snapshot);
    let scope = (0..32).fold(expr::Scope::default(), |s, i| {
        s.with(Some(format!("v{i}")), Some(format!("x{i}")), false)
    });
    for (i, n) in p.nodes.iter().enumerate() {
        let element = projection::nodes::plan_element(p, &n);
        record(
            "value",
            format!("node:{i}"),
            active::events::reach::admit(p, i),
        );
        for id in n.bindings.iter() {
            let b = p.binding(id);
            let site = format!("binding:{}", id.0);
            if live {
                for e in expressions(p, b.expr, &scope) {
                    record("expression", site.clone(), Err(e));
                }
            }
            let value = expr::lower(p, b.expr, &scope);
            if b.kind == BindingKind::Prop {
                let prop = PropId::from_wire(b.id).expect("validated property");
                if let (Ok((tag, ns)), Ok(value)) = (&element, &value) {
                    if prop == PropId::NavigationBack {
                        if let Ok(text) = serde_json::from_str::<String>(value) {
                            if !text.is_empty() {
                                record(
                                    "value",
                                    site.clone(),
                                    projection::props::attribute(
                                        prop,
                                        &exact_kernel::PropValue::Str(text.into()),
                                        tag,
                                        ns,
                                        &[],
                                    )
                                    .map(|_| ()),
                                );
                            }
                        }
                        continue;
                    }
                    let structural = n.node_type == NodeType::Head as u8
                        && crate::head::field(prop).is_some()
                        || matches!(
                            prop,
                            PropId::Text | PropId::SemanticTag | PropId::NavigationKey
                        )
                        || prop == PropId::ListRows && n.node_type == NodeType::List as u8
                        || matches!(prop, PropId::NavigationBack)
                            && (routes::joined(p) || routes::input(p))
                        || [
                            PropId::AccessibilityRole,
                            PropId::AccessibilityHeadingLevel,
                            PropId::FontShorthand,
                        ]
                        .contains(&prop)
                            && n.bindings.iter().any(|id| {
                                p.binding(id).id == PropId::AccessibilityHeadingLevel as u16
                            });
                    if !structural {
                        record(
                            "value",
                            site.clone(),
                            projection::props::expression_at(p, i, prop, value, tag, ns)
                                .map(|_| ()),
                        );
                    }
                }
            }
            if !live && active::reads_state(p, b.expr) {
                record(
                    "value",
                    site.clone(),
                    lowering::lower(p, b.expr).map(|_| ()),
                );
                if b.kind != BindingKind::Prop
                    || ![
                        PropId::Text as u16,
                        PropId::Value as u16,
                        PropId::ImageSource as u16,
                    ]
                    .contains(&b.id)
                {
                    record(
                        "value",
                        site,
                        Err("active binding beyond text, input value or image source".into()),
                    );
                }
            }
        }
        for id in n.handlers.iter() {
            let h = p.handler(id);
            let site = format!("handler:{}", id.0);
            if crate::snapshot::navigation(
                p,
                exact_plan::NodesId(i as u32),
                element.as_ref().is_ok_and(|(t, _)| t == "a"),
            ) {
                continue;
            }
            for code in
                std::iter::once(p.action(h.action).body).chain(h.args.iter().map(|a| p.arg(a).expr))
            {
                if live {
                    for e in expressions(p, code, &scope) {
                        record("expression", site.clone(), Err(e));
                    }
                } else {
                    let args = (0..p.action(h.action).params.len)
                        .map(|_| lowering::Expr::Input)
                        .collect::<Vec<_>>();
                    record(
                        "value",
                        site.clone(),
                        lowering::parameters(p, code, &args).map(|_| ()),
                    );
                }
            }
        }
        if !live
            && admission::repeated(p, n.parent, n.arm)
            && (!n.handlers.is_empty()
                || n.bindings
                    .iter()
                    .any(|b| active::reads_state(p, p.binding(b).expr)))
        {
            record(
                "value",
                format!("node:{i}"),
                Err("web.repeated-active-site".into()),
            );
        }
    }
    for &id in resource::slots(p) {
        let s = &p.slots[id as usize];
        let site = format!("slot:{id}");
        record("value", site.clone(), resource::sources::state(p, s));
        for e in expressions(p, s.init, &scope) {
            record("expression", site.clone(), Err(e));
        }
    }
    for (i, r) in p.resources.iter().enumerate() {
        let site = format!("resource:{i}:{}", p.str(r.name));
        record(
            "value",
            site.clone(),
            resource::sources::resource(p, r).map(|_| ()),
        );
        record(
            "value",
            site.clone(),
            resource::sources::decode(p, r.ty, "v").map(|_| ()),
        );
        record(
            "value",
            site.clone(),
            resource::sources::arguments(p, r).map(|_| ()),
        );
        if resource::sources::keyed(p) {
            record(
                "value",
                site.clone(),
                resource::sources::keyed_row(p, r).map(|_| ()),
            );
        }
        if let Some(f) = p
            .fetches
            .iter()
            .find(|f| p.str(p.sources[f.source.0 as usize].name) == p.str(r.source))
        {
            record(
                "value",
                site.clone(),
                resource::sources::request(p, f).map(|_| ()),
            );
        } else {
            record(
                "value",
                site.clone(),
                Err("resource needs a declared source".into()),
            );
        }
        for code in active::resource_inputs(p, r) {
            for e in expressions(p, code, &scope) {
                record("expression", site.clone(), Err(e));
            }
        }
    }
    for (i, r) in p.regions.iter().enumerate() {
        for code in [r.subject, r.key] {
            if live {
                for e in expressions(p, code, &scope) {
                    record("expression", format!("region:{i}"), Err(e));
                }
            } else if active::reads_state(p, code) {
                record(
                    "value",
                    format!("region:{i}"),
                    Err("mutable region structure".into()),
                );
            }
        }
    }
    for (i, t) in p.timers.iter().enumerate() {
        let mut single = exact_plan::Plan::clone(p);
        single.timers = vec![t.clone()];
        if let Some(why) = admission::clock::requirement(&Plan::new(&single), snapshot) {
            record("value", format!("timer:{i}"), Err(why.into()));
        }
        for code in [t.gate, t.key, p.action(t.action).body] {
            for e in expressions(p, code, &scope) {
                record("expression", format!("timer:{i}"), Err(e));
            }
        }
    }
    for (name, count) in [
        ("a sequence clock", p.sequences.len()),
        ("a module event", p.module_events.len()),
        ("a drawing surface", p.surfaces.len()),
        ("an interactive look", p.looks.len()),
        ("an external font", p.faces.len()),
        ("an animation", p.keyframes.len()),
    ] {
        for i in 0..count {
            record("value", format!("{name}:{i}"), Err(name.into()));
        }
    }
    if routes::enabled(p) {
        record(
            "value",
            "plan:routes".into(),
            routes::admit(p).map_err(|e| e.message),
        );
    }
    out.into_iter().collect()
}

fn expressions(p: &Plan, code: Code, scope: &expr::Scope) -> BTreeSet<String> {
    use expr::Disposition;
    let mut out = BTreeSet::new();
    let mut bodies = BTreeSet::from([(code.offset, code.len)]);
    for i in active::walk(p, vec![code]) {
        if i.op == exact_plan::Opcode::LoadDerive {
            let body = p.derives[i.args[0] as usize].body;
            bodies.insert((body.offset, body.len));
        }
        if let Disposition::Refused(_) = expr::opcode(i.op) {
            out.insert(format!("resource {:?} lowering", i.op));
        }
        if i.op == exact_plan::Opcode::Call {
            let f = exact_plan::Stdlib::from_wire(i.args[0] as u8).expect("validated function");
            if let Disposition::Refused(_) = expr::function(f) {
                out.insert(format!("resource standard function:{f:?}"));
            }
        }
    }
    for (offset, len) in bodies {
        out.extend(expr::audit(p, Code { offset, len }, scope));
    }
    out
}

#[cfg(test)]
#[path = "audit_tests.rs"]
mod tests;
