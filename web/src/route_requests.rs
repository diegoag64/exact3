//! The request started by the document is handed to the first accepted turn.
use crate::{active, expr, mutation, plan::Plan, regions, resource::quote, resource::sources};
use exact_plan::{Opcode, RenderPolicy, Stdlib, TypeKind, Value};
use exact_runner::Runner;
use std::collections::BTreeSet;

pub(crate) const ACTIVATE: &str = "const launchScript=document.head.querySelector('script[data-exact-route-requests]');let launch=launchScript.exactLaunch;const {routeRows,paramNames,routeURL,routePathname,urlEncode,encode,formatters,fetchRequest}=launch;launch.attach();queueMicrotask(()=>{launch.retire();launch=null;launchScript.remove();});";

#[derive(Default)]
pub(crate) struct Launch {
    pub html: String,
    pub sources: BTreeSet<usize>,
}

pub(crate) fn document(plan: &Plan, runner: &Runner<()>) -> Result<Launch, String> {
    if plan.resources.is_empty()
        || plan.facts.cold_region.is_some()
        || !super::stateful(plan)
        || !super::enabled(plan)
        || !plan.mutations.is_empty()
        || sources::keyed(plan)
        || sources::platforms(plan)
    {
        return Ok(Launch::default());
    }
    let Value::Record(entry) = regions::top(plan, runner)? else {
        return Err("The early request needs a route entry".into());
    };
    let name = entry
        .get(1)
        .and_then(Value::as_str)
        .ok_or("The early request needs a route name")?;
    if !plan.routes.iter().any(|row| entry_matches(plan, row, name)) {
        return Ok(Launch::default());
    }

    let draft = Plan::new(plan);
    let mut calls = String::new();
    let mut sources = BTreeSet::new();
    let mut formatters = Vec::new();
    for (index, row) in plan.resources.iter().enumerate() {
        if row.keep || row.placeholder.is_some() {
            continue;
        }
        let guard = match row.gate.iter().next().map(|arg| plan.arg(arg).expr) {
            None => None,
            Some(code) if regions::route_name_guard(plan, code).is_some() => {
                if !matches!(regions::evaluate(plan, runner, code), Ok(Value::Bool(true))) {
                    continue;
                }
                None
            }
            Some(code) if url_inputs(plan, vec![code]) == Some(true) => {
                let Ok(guard) = expr::startup(&draft, code) else {
                    continue;
                };
                Some(guard)
            }
            Some(_) => continue,
        };
        let Some((source, fetch)) = plan
            .fetches
            .iter()
            .enumerate()
            .find(|(_, fetch)| plan.sources[fetch.source.0 as usize].name == row.source)
        else {
            continue;
        };
        if plan.str(fetch.method) != "GET"
            || sources::carried(plan, fetch)
            || plan.sources[fetch.source.0 as usize]
                .params
                .iter()
                .any(|param| {
                    plan.type_(plan.source_params[param.0 as usize].ty).kind != TypeKind::String
                })
        {
            continue;
        }
        let args: Vec<_> = row.args.iter().map(|arg| plan.arg(arg).expr).collect();
        if url_inputs(plan, args.clone()) != Some(true) {
            continue;
        }
        let Ok(args) = args
            .into_iter()
            .map(|code| expr::startup(&draft, code))
            .collect::<Result<Vec<_>, _>>()
        else {
            continue;
        };
        if sources.insert(source) {
            formatters.push(format!("{source}:{}", mutation::request(&draft, fetch)?));
            let args = format!("[{}]", args.join(","));
            let args = if let Some(guard) = guard {
                format!("({guard})?{args}:null")
            } else {
                args
            };
            calls.push_str(&format!("start({index},{source},()=>{args});"));
        }
    }
    if calls.is_empty() {
        return Ok(Launch::default());
    }

    let helpers = draft.facts.expr_helpers.get().definitions(false, false)?;
    let boot = launch_template(
        include_str!("route-request-launch.js"),
        plan.facts.development,
    )?;
    let dev_cold = if plan.facts.development {
        "||globalThis.exactSessionCold"
    } else {
        ""
    };
    let definitions = super::url_prelude(plan);
    let transport = transport(include_str!("request-transport.js"), true, true)?;
    let formatters = formatters.join(",");
    let name = quote(name);
    let html = format!(
        "<script data-exact-route-requests>(()=>{{{definitions}{helpers}{transport}const encode=value=>urlEncode(String(value)),formatters={{{formatters}}};{boot}if(entry?.row.name!=={name}{dev_cold}||!launchEntry||launchEntry.getState()?.router)return;const routeTop=entryProjection(entry);{calls}}})();</script>",
    );
    Ok(Launch { html, sources })
}

fn entry_matches(plan: &Plan, row: &exact_plan::RoutesRow, name: &str) -> bool {
    let exact_plan::RoutesRow {
        name: route,
        pattern,
        render,
        notfound,
        parent: _,
        tab: _,
        activate: _,
        paint: _,
        pages: _,
        pages_args: _,
    } = row;
    !notfound
        && plan.str(*route) == name
        && *render == RenderPolicy::Request
        && (!plan.query_params.is_empty()
            || plan
                .str(*pattern)
                .split('/')
                .any(|part| part.starts_with(':')))
}

// Only URL fields and pure scalar operations can run ahead of a visit.
fn url_inputs(plan: &Plan, codes: Vec<exact_plan::Code>) -> Option<bool> {
    let mut uses_parameter = false;
    for op in active::walk(plan, codes) {
        match op.op {
            Opcode::LoadSlot if plan.router.is_some_and(|id| u64::from(id.0) == op.args[0]) => (),
            Opcode::Field => uses_parameter |= op.args[0] == 4,
            Opcode::Call => match Stdlib::from_wire(op.args[0] as u8) {
                Some(Stdlib::Top) => (),
                Some(Stdlib::SearchParam) => uses_parameter = true,
                _ => return None,
            },
            Opcode::LoadDerive
            | Opcode::Str
            | Opcode::Bool
            | Opcode::Concat
            | Opcode::Eq
            | Opcode::Ne
            | Opcode::Not
            | Opcode::BindLocal
            | Opcode::LoadLocal
            | Opcode::DropLocal
            | Opcode::Jump
            | Opcode::JumpIfFalse
            | Opcode::Return => (),
            _ => return None,
        }
    }
    Some(uses_parameter)
}

fn launch_template(template: &str, development: bool) -> Result<String, String> {
    for marker in ["/*work{*/", "/*}else{*/", "/*}work*/"] {
        if template.matches(marker).count() != 5 {
            return Err(format!("Restore the launch work alternatives: {marker}"));
        }
    }
    Ok(super::select_template(template, "work", development)
        .lines()
        .map(str::trim)
        .collect())
}

pub(crate) fn wire_transport(
    source: &str,
    launch: bool,
    normalized: bool,
) -> Result<String, String> {
    let prepare = if launch {
        "const requestFor=(source,args)=>{const request=sources[source](args);if(launch)Object.defineProperty(request,'args',{value:args});return request;};"
    } else {
        "const requestFor=(source,args)=>sources[source](args);"
    };
    let carrier = if launch {
        "function carry(capability,request,controller,forced){const e=book.get(capability),held=launch?.take(e.resource,request,forced,routeTop()[2]);if(held)e.controller=held.controller;(held?held.reply:fetchRequest(request,controller,forced)).then(reply=>complete(capability,reply));}".to_owned()
    } else {
        transport(include_str!("request-transport.js"), false, normalized)?
    };
    let encode = if launch {
        ""
    } else {
        "const encode=value=>encodeURIComponent(String(value)).replace(/[!'()*]/g,c=>'%'+c.charCodeAt(0).toString(16).toUpperCase());"
    };
    let mut source = source.to_owned();
    for (anchor, content) in [
        ("/*request.factory*/", prepare),
        ("/*request.encode*/", encode),
        ("/*request.transport*/", &carrier),
    ] {
        source = active::events::replace_once(&source, anchor, content)?;
    }
    Ok(source)
}

fn transport(template: &str, shared: bool, normalized: bool) -> Result<String, String> {
    for marker in ["/*reply{*/", "/*}else{*/", "/*}reply*/"] {
        if template.matches(marker).count() != 4 {
            return Err(format!(
                "Restore the transport reply alternatives: {marker}"
            ));
        }
    }
    let (signature, send) = if shared {
        (
            "fetchRequest(request,controller,forced,referrer)",
            "if(referrer)options.referrer=referrer;return ",
        )
    } else {
        ("carry(capability,request,controller,forced)", "")
    };
    // Delivery failures belong to the delivery door, outside the fetch rejection path.
    let finish = if normalized && !shared {
        ".then(reply=>complete(capability,reply))"
    } else {
        ""
    };
    let body = super::select_template(template.trim_end(), "reply", !normalized);
    let body = active::events::replace_once(&body, "/*request.dispatch*/", send)?;
    let body = active::events::replace_once(&body, "/*request.finish*/", finish)?;
    Ok(format!("function {signature}{{{body}}}"))
}

#[test]
fn seeded_route_request_templates_refuse_missing_and_duplicate_hooks() {
    let template = include_str!("mutation.js");
    for anchor in [
        "/*request.factory*/",
        "/*request.encode*/",
        "/*request.transport*/",
    ] {
        for seed in ["".to_owned(), anchor.repeat(2)] {
            assert!(wire_transport(&template.replacen(anchor, &seed, 1), true, true).is_err());
        }
    }
    let template = include_str!("request-transport.js");
    for anchor in ["/*request.dispatch*/", "/*request.finish*/", "/*reply{*/"] {
        for seed in ["".to_owned(), anchor.repeat(2)] {
            assert!(transport(&template.replacen(anchor, &seed, 1), true, true).is_err());
        }
    }
    let template = include_str!("route-request-launch.js");
    for seed in ["", "/*work{*//*work{*/"] {
        assert!(launch_template(&template.replacen("/*work{*/", seed, 1), true).is_err());
    }
}
