//! The request started by the document is handed to the first accepted turn.
use crate::{active, expr, mutation, plan::Plan, regions, resource::quote, resource::sources};
use exact_plan::{Code, Opcode, RenderPolicy, Stdlib, StrId, TypeKind, Value};
use exact_runner::{vm, Runner};
use std::collections::BTreeSet;

pub(crate) const ACTIVATE: &str = "const launchScript=r.exactLaunchScript;delete r.exactLaunchScript;let launch=launchScript.exactLaunch;const {routeRows,paramNames,routeURL,routePathname,urlEncode,encode,formatters,fetchRequest,requestArgs}=launch;launch.attach();queueMicrotask(()=>{launch.retire();launch=null;launchScript.remove();});";

#[derive(Default)]
pub(crate) struct Launch {
    pub html: String,
    pub sources: BTreeSet<usize>,
}

pub(crate) fn document(plan: &Plan, runner: &Runner<()>) -> Result<Launch, String> {
    // The paired lab check publishes the same fixture through the ordinary request path.
    #[cfg(debug_assertions)]
    if std::env::var_os("EXACT_ROUTE_REQUESTS_TEST_ORDINARY").is_some_and(|mode| mode == "1") {
        return Ok(Launch::default());
    }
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
    let mut early = false;
    for (index, row) in plan.resources.iter().enumerate() {
        let gate = row.gate.iter().next().map(|arg| plan.arg(arg).expr);
        let gate = match gate.and_then(|code| route_gate(plan, name, code)) {
            Some(false) => continue,
            Some(true) => None,
            None => gate,
        };
        let Some((source, fetch)) = plan
            .fetches
            .iter()
            .enumerate()
            .find(|(_, fetch)| plan.sources[fetch.source.0 as usize].name == row.source)
        else {
            return Ok(Launch::default());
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
            return Ok(Launch::default());
        }
        let args: Vec<_> = row.args.iter().map(|arg| plan.arg(arg).expr).collect();
        let guard_inputs = inputs(plan, gate.into_iter().collect());
        let arg_inputs = inputs(plan, args.clone());
        let may_refuse = guard_inputs.fallible || arg_inputs.fallible;
        let selected = arg_inputs.parameter && !row.keep && row.placeholder.is_none();
        let preparation = || -> Option<String> {
            if guard_inputs.state || arg_inputs.state {
                return None;
            }
            let args = args
                .into_iter()
                .map(|code| expr::startup(&draft, code))
                .collect::<Result<Vec<_>, _>>()
                .ok()?;
            let args = args.join(",");
            let prepare = if selected {
                format!("start({index},{source},[{args}])")
            } else if plan.facts.development {
                format!("void (work.prepared++,formatters[{source}]([{args}]))")
            } else {
                format!("void formatters[{source}]([{args}])")
            };
            if let Some(code) = gate {
                let guard = expr::startup(&draft, code).ok()?;
                Some(format!("({guard})?{prepare}:null"))
            } else {
                Some(prepare)
            }
        };
        let Some(prepare) = preparation() else {
            if may_refuse {
                return Ok(Launch::default());
            }
            continue;
        };
        if sources.insert(source) {
            formatters.push(format!("{source}:{}", mutation::request(&draft, fetch)?));
        }
        early |= selected;
        calls.push_str(&prepare);
        calls.push(',');
    }
    if !early {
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
        "<script data-exact-route-requests>(()=>{{{definitions}{helpers}{transport}const encode=value=>urlEncode(String(value)),formatters={{{formatters}}},requestArgs=Symbol();{boot}if(entry?.row.name!=={name}{dev_cold}||!launchEntry||launchEntry.getState()?.router)return;const top=[,{name},entry.url,,paramNames.map(n=>entry.params[n])],routeTop=()=>top;try{{for(const send of [{calls}])send?.();}}catch{{}}}})();</script>",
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

#[derive(Clone, Copy, PartialEq)]
enum GateValue<'a> {
    Router,
    Entry,
    Text(&'a str),
    Bool(bool),
    Unknown,
    Local(usize, bool),
}

fn route_gate(plan: &exact_plan::Plan, name: &str, code: Code) -> Option<bool> {
    let mut proof = GateProof {
        plan,
        name,
        fuel: 256,
    };
    match proof.code(code)? {
        GateValue::Bool(value) => Some(value),
        _ => None,
    }
}

struct GateProof<'a> {
    plan: &'a exact_plan::Plan,
    name: &'a str,
    fuel: usize,
}

impl<'a> GateProof<'a> {
    fn code(&mut self, code: Code) -> Option<GateValue<'a>> {
        let ops = vm::instructions(self.plan.code(code))
            .collect::<Result<Vec<_>, _>>()
            .ok()?;
        self.branch(&ops, 0, Vec::new(), Vec::new())
    }

    // A proof for this document leaves the path and query unknown. Unknown
    // branches must agree, and an unsupported instruction gives up the proof.
    fn branch(
        &mut self,
        ops: &[vm::Instruction],
        mut at: usize,
        mut stack: Vec<GateValue<'a>>,
        mut locals: Vec<GateValue<'a>>,
    ) -> Option<GateValue<'a>> {
        use GateValue::*;
        loop {
            self.fuel = self.fuel.checked_sub(1)?;
            let op = ops.get(at)?;
            let id = op.args[0] as usize;
            at += 1;
            let target = || ops.binary_search_by_key(&id, |op| op.pc).ok();
            let value = match op.op {
                Opcode::LoadSlot if self.plan.router.is_some_and(|slot| slot.0 as usize == id) => {
                    Router
                }
                Opcode::LoadDerive => self.code(self.plan.derives[id].body)?,
                Opcode::Field => match (stack.pop()?, id) {
                    (Entry, 1) => Text(self.name),
                    (Entry, 2 | 4) | (Unknown, _) => Unknown,
                    _ => return None,
                },
                Opcode::Call if id == Stdlib::Top as usize && stack.pop()? == Router => Entry,
                Opcode::Call if id == Stdlib::SearchParam as usize => {
                    stack.pop()?;
                    if stack.pop()? != Entry {
                        return None;
                    }
                    Unknown
                }
                Opcode::Str => Text(self.plan.str(StrId(id as u32))),
                Opcode::Bool => Bool(id != 0),
                Opcode::Eq | Opcode::Ne => match (stack.pop()?, stack.pop()?) {
                    (Text(a), Text(b)) => Bool((a == b) == (op.op == Opcode::Eq)),
                    (Bool(a), Bool(b)) => Bool((a == b) == (op.op == Opcode::Eq)),
                    _ => Unknown,
                },
                Opcode::Concat => {
                    stack.pop()?;
                    stack.pop()?;
                    Unknown
                }
                Opcode::Not => match stack.pop()? {
                    Bool(value) => Bool(!value),
                    Local(index, negated) => Local(index, !negated),
                    _ => Unknown,
                },
                Opcode::BindLocal => {
                    locals.push(stack.pop()?);
                    continue;
                }
                Opcode::LoadLocal => {
                    let value = *locals.get(id)?;
                    let next = ops.get(at)?.op;
                    let branch = next == Opcode::JumpIfFalse
                        || next == Opcode::Not && ops.get(at + 1)?.op == Opcode::JumpIfFalse;
                    if value == Unknown && branch {
                        Local(id, false)
                    } else {
                        value
                    }
                }
                Opcode::DropLocal => {
                    locals.pop()?;
                    continue;
                }
                Opcode::Jump => {
                    at = target()?;
                    continue;
                }
                Opcode::JumpIfFalse => {
                    match stack.pop()? {
                        Bool(true) => (),
                        Bool(false) => at = target()?,
                        condition => {
                            let mut other = locals.clone();
                            if let Local(index, negated) = condition {
                                locals[index] = Bool(!negated);
                                other[index] = Bool(negated);
                            }
                            let no = self.branch(ops, target()?, stack.clone(), other)?;
                            let yes = self.branch(ops, at, stack, locals)?;
                            return Some(if no == yes { no } else { Unknown });
                        }
                    }
                    continue;
                }
                Opcode::Return => return stack.pop(),
                _ => return None,
            };
            stack.push(value);
        }
    }
}

#[derive(Default)]
struct Inputs {
    parameter: bool,
    state: bool,
    fallible: bool,
}

// A late resource that can refuse preparation must also be checked before any GET leaves.
fn inputs(plan: &Plan, codes: Vec<Code>) -> Inputs {
    let mut inputs = Inputs::default();
    for op in active::walk(plan, codes) {
        match op.op {
            Opcode::LoadSlot if plan.router.is_some_and(|id| u64::from(id.0) == op.args[0]) => (),
            Opcode::LoadSlot | Opcode::LoadResource => inputs.state = true,
            Opcode::Field => inputs.parameter |= op.args[0] == 4,
            Opcode::Call => match Stdlib::from_wire(op.args[0] as u8) {
                Some(Stdlib::Top) => (),
                Some(Stdlib::SearchParam) => inputs.parameter = true,
                Some(Stdlib::EncodeRouteSegment | Stdlib::EncodeURIComponent) => {
                    inputs.fallible = true
                }
                _ => {
                    return Inputs {
                        state: true,
                        fallible: true,
                        ..inputs
                    };
                }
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
            _ => {
                return Inputs {
                    state: true,
                    fallible: true,
                    ..inputs
                };
            }
        }
    }
    inputs
}

fn launch_template(template: &str, development: bool) -> Result<String, String> {
    for marker in ["/*work{*/", "/*}else{*/", "/*}work*/"] {
        if template.matches(marker).count() != 7 {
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
        "const requestFor=(source,args)=>{const request=sources[source](args);if(launch)request[requestArgs]=args;return request;};"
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
    let (signature, referrer, send) = if shared {
        (
            "fetchRequest(request,controller,forced,referrer)",
            ",referrer",
            "return ",
        )
    } else {
        ("carry(capability,request,controller,forced)", "", "")
    };
    // Delivery failures belong to the delivery door, outside the fetch rejection path.
    let finish = if normalized && !shared {
        ".then(reply=>complete(capability,reply))"
    } else {
        ""
    };
    let body = super::select_template(template.trim_end(), "reply", !normalized);
    let body = active::events::replace_once(&body, "/*request.referrer*/", referrer)?;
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
    for anchor in [
        "/*request.referrer*/",
        "/*request.dispatch*/",
        "/*request.finish*/",
        "/*reply{*/",
    ] {
        for seed in ["".to_owned(), anchor.repeat(2)] {
            assert!(transport(&template.replacen(anchor, &seed, 1), true, true).is_err());
        }
    }
    let template = include_str!("route-request-launch.js");
    for seed in ["", "/*work{*//*work{*/"] {
        assert!(launch_template(&template.replacen("/*work{*/", seed, 1), true).is_err());
    }
}
