//! The request started by the document is handed to the first accepted turn.
use crate::{active, expr, mutation, plan::Plan, regions, resource::quote, resource::sources};
use exact_plan::{Code, Opcode, RenderPolicy, Stdlib, StrId, TypeKind, Value};
use exact_runner::{vm, Runner};
use std::collections::BTreeSet;

pub(crate) fn attach_launch(startup: bool) -> String {
    const ATTACH: &str = "const launchScript=r.exactLaunchScript;delete r.exactLaunchScript;let launch=launchScript.exactLaunch;";
    const SHARE: &str = "const {routeRows,paramNames,routeURL,routePathname,urlEncode,encode,formatters,fetchRequest,requestArgs}=launch;";
    const RETIRE: &str = "launch.retire();launch=null;launchScript.remove();";
    if startup {
        format!("{ATTACH}launchScript.remove();{SHARE}")
    } else {
        format!("{ATTACH}{SHARE}launch.attach();queueMicrotask(()=>{{{RETIRE}}});")
    }
}

#[derive(Default)]
pub(crate) struct Launch {
    pub html: String,
    pub sources: BTreeSet<usize>,
}

pub(crate) fn initial_read(plan: &Plan, runner: &Runner<()>) -> bool {
    if plan.resources.is_empty() || !super::stateful(plan) {
        return false;
    }
    let Ok(Value::Record(entry)) = regions::top(plan, runner) else {
        return false;
    };
    let Some(name) = entry.get(1).and_then(Value::as_str) else {
        return false;
    };
    plan.resources.iter().any(|row| {
        row.gate
            .iter()
            .next()
            .is_none_or(|arg| route_gate(plan, name, plan.arg(arg).expr) != Some(false))
    })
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
        // A declared source's `keep` is a native host's (LLP 1162.000 D2): the page asks as
        // it would without it.
        let selected = arg_inputs.parameter && row.placeholder.is_none();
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
    let transport = transport(include_str!("request-transport.js"), true, true, false)?;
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
                Opcode::LoadSlot => Unknown,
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

#[derive(Clone, Copy)]
pub(crate) struct Startup {
    pub development: bool,
    pub mutations: bool,
}

const TRACE_REQUEST: &str = "const {request}=entry,forced=entry.forced||false;work.push({ticket,forced,method:request.method,url:request.url,body:request.body,headers:request.headers});";
// Claim before yielding so the launch script's retirement preserves the reply.
const LAUNCH_TAKE: &str = "const {request,forced=false}=entry,held=launch?.take(entry.resource,request,forced,routeTop()[2]);if(held)entry.controller=held.controller;";

// A visible document can outlive a navigation whose signal never aborts.
const STARTUP_BOUNDARY: &str = concat!(
    "let adoption,cold;function startupBoundary(activate){",
    "if(document.hidden||document.prerendering)return;",
    "if(activate)adoption=true;",
    "/*control.entry*/let resume=activate;let timer=setTimeout(open);let held;",
    "const listener=new AbortController(),options={signal:listener.signal,capture:true};",
    "/*control.wake*/function open(event){",
    "if(timer===null||!hidden&&(document.hidden||event?.persisted===false/*control.show*/||event?.isTrusted===false))return;",
    "/*control.wait*/const waiting=activate&&adoption?.aborted===false&&!event?.persisted;",
    "if(waiting&&!held){",
    "held=true;clearTimeout(timer);timer=setTimeout(open,250);",
    "addEventListener('pointerdown',open,options);addEventListener('keydown',open,options);return;",
    "}",
    "clearTimeout(timer);timer=null;listener.abort();",
    "if(hidden)return;",
    "if(!waiting)return resume();",
    // Publish the view while the browser owns the entry.
    "const writers=[stamp,writeRecord];stamp=writeRecord=()=>{};",
    "try{resume();}finally{[stamp,writeRecord]=writers;}}",
    "addEventListener('visibilitychange',open,options);addEventListener('pageshow',open,options);",
    "return activate||new Promise(done=>resume=done);}",
);

const STARTUP_ACCEPTS: &str = concat!(
    "function startupAccepts(entry){if(entry.status!=='Pending')return false;",
    "const row=resources[entry.resource];if(row?.active===entry&&row.enabled)return true;",
    "entry.status='Cancelled';cancelled.push(entry.capability.ticket);entry.controller?.abort();return false;}",
);

pub(crate) fn startup_activation(
    js: &mut String,
    launch: bool,
    development: bool,
    scroll: bool,
    restore_controls: bool,
    cold_press: bool,
    controls: &crate::control::Hooks,
) {
    let (entry, show, wake, wait) = if restore_controls && !controls.ordinary {
        (
            "const back=activate&&performance.getEntriesByType('navigation')[0]?.type==='back_forward'&&performance.now()+250;let ready;",
            "&&!back",
            concat!(
                "if(back&&document.readyState!=='complete'){",
                "const parsed=()=>setTimeout(()=>setTimeout(()=>{ready=true;if(timer===null)controlSnapshot();else if(!controlRestored)open()}));",
                "if(document.readyState==='loading')document.addEventListener('DOMContentLoaded',parsed,{once:true});else parsed();}",
            ),
            concat!(
                "if(back&&!hidden&&!controlRestored){const left=back-performance.now();",
                "if(left>0&&!ready&&document.readyState!=='complete'){",
                "clearTimeout(timer);timer=setTimeout(open,left);return;}captureControls();}",
            ),
        )
    } else {
        ("", "", "", "")
    };
    js.push_str(
        &STARTUP_BOUNDARY
            .replace("/*control.entry*/", entry)
            .replace("/*control.show*/", show)
            .replace("/*control.wake*/", wake)
            .replace("/*control.wait*/", wait),
    );
    if scroll {
        js.push_str("let startupScroll;");
    }
    js.push_str("function activate(){try{if(routeOpen())return;");
    if scroll {
        js.push_str("startupScroll=startupScroll?.();");
    }
    js.push_str("adopt(r,view());adoption=undefined;");
    let early = controls.activates_early() || cold_press;
    if early && development {
        js.push_str("if(globalThis.exactSessionCold){");
        controls.finish_adoption(js, cold_press, "true");
        js.push_str("return;}");
    } else if development {
        js.push_str("if(globalThis.exactSessionCold)return;");
    }
    js.push_str("cold=startupBoundary();");
    if controls.ordinary {
        js.push_str("if(turn(()=>{})==='CommitRefused')throw turn.error;");
        if early {
            js.push_str("controlActivate();");
        }
        if restore_controls {
            js.push_str("if(controlRestored)controlSnapshot();");
        }
    } else if early {
        js.push_str("const refused=turn(()=>{})==='CommitRefused';");
        if restore_controls {
            js.push_str("if(!refused&&controlRestored)controlSnapshot();");
        }
        controls.finish_adoption(js, cold_press, "refused");
        js.push_str("if(refused)throw turn.error;");
    } else {
        js.push_str("if(turn(()=>{})==='CommitRefused')throw turn.error;");
        if restore_controls {
            js.push_str("if(controlRestored)controlSnapshot();");
        }
    }
    js.push_str("}finally{cold=null;");
    if scroll {
        js.push_str("startupScroll=undefined;");
    }
    if restore_controls {
        js.push_str("controlRestored=undefined;");
    }
    if launch {
        js.push_str("launch.retire();launch=null;");
    }
    js.push_str("}}if(");
    if development {
        js.push_str("globalThis.exactSessionCold||");
    }
    js.push_str("!startupBoundary(activate))activate();");
    if scroll {
        js.push_str(concat!(
            "if(adoption){const x=scrollX,y=scrollY,nodes=Array.from(routeScrollers(),n=>[n,n.scrollLeft,n.scrollTop]);",
            "startupScroll=()=>x!==scrollX||y!==scrollY||nodes.some(([n,left,top])=>n.scrollLeft!==left||n.scrollTop!==top);}",
        ));
    }
    js.push_str("})();</script>");
}

fn startup_carrier(sender: &str, launch: bool, mutations: bool) -> String {
    // The launcher compares entry objects, whose identity changes on replaceState.
    let claim = if launch {
        format!("launch?.attach();{LAUNCH_TAKE}")
    } else {
        String::new()
    };
    let held = if launch { ",held" } else { "" };
    let mutation = if mutations {
        "||entry.mutation!==undefined"
    } else {
        ""
    };
    format!(
        "{STARTUP_ACCEPTS}{sender}function carry(entry){{{claim}\
         if(!cold{mutation})return sendRequest(entry,undefined{held});\
         const referrer=location.href;cold.then(()=>{{if(!startupAccepts(entry))return;\
         try{{sendRequest(entry,referrer{held});}}catch(error){{complete(entry.capability,{{kind:'Network',message:error.message}});}}}});}}"
    )
}

pub(crate) fn wire_transport(
    source: &str,
    launch: bool,
    startup: Option<Startup>,
    normalized: bool,
) -> Result<String, String> {
    let prepare = if launch {
        "const requestFor=(source,args)=>{const request=sources[source](args);if(launch)request[requestArgs]=args;return request;};"
    } else {
        "const requestFor=(source,args)=>sources[source](args);"
    };
    let encode = if launch {
        ""
    } else {
        "const encode=value=>encodeURIComponent(String(value)).replace(/[!'()*]/g,c=>'%'+c.charCodeAt(0).toString(16).toUpperCase());"
    };
    let template = include_str!("request-transport.js");
    let carrier = match (startup, launch) {
        (Some(startup), true) => startup_carrier(
            "function sendRequest(entry,referrer,held){const {capability,request,forced=false}=entry;(held?.reply??fetchRequest(request,entry.controller=new AbortController(),forced,referrer)).then(reply=>complete(capability,reply));}",
            true,
            startup.mutations,
        ),
        (Some(startup), false) => startup_carrier(
            &transport(template, false, normalized, true)?,
            false,
            startup.mutations,
        ),
        (None, true) => "function carry(capability,request,controller,forced){const e=book.get(capability),held=launch?.take(e.resource,request,forced,routeTop()[2]);if(held)e.controller=held.controller;(held?held.reply:fetchRequest(request,controller,forced)).then(reply=>complete(capability,reply));}".to_owned(),
        (None, false) => transport(template, false, normalized, false)?,
    };
    let grant = if startup.is_some() {
        ";book.set(capability,Object.assign(entry,{capability,status:'Pending'}));"
    } else {
        ",controller=new AbortController();Object.assign(entry,{capability,controller,status:'Pending'});book.set(capability,entry);"
    };
    let send = match startup {
        Some(Startup {
            development: true, ..
        }) => format!("{TRACE_REQUEST}carry(entry);"),
        Some(_) => "carry(entry);".into(),
        None => format!("{TRACE_REQUEST}carry(capability,request,controller,forced);"),
    };
    let decode = if startup.is_some_and(|startup| !startup.mutations) {
        "const row=resources[entry.resource],{source,origin}=row;"
    } else {
        "const row=entry.mutation===undefined?resources[entry.resource]:mutations[entry.mutation],source=entry.mutation===undefined?row.source:sourceNames[entry.source],origin=entry.mutation===undefined?row.origin:origins[entry.source];"
    };
    let carrier = carrier + "\n";
    let (direct, deferred, retirement) = if startup.is_some() {
        ("", carrier.as_str(), "entry.controller?.abort();")
    } else {
        (carrier.as_str(), "", "entry.controller.abort();")
    };
    let mut source = source.to_owned();
    for (anchor, content) in [
        ("/*request.factory*/", prepare),
        ("/*request.encode*/", encode),
        ("/*request.transport*/", direct),
        ("/*request.startup*/", deferred),
        ("/*request.grant*/", grant),
        ("/*request.send*/", &send),
        ("/*request.decode*/", decode),
    ] {
        source = active::events::replace_once(&source, anchor, content)?;
    }
    const RETIRE: &str = "entry.controller/*request.retire*/.abort();";
    if source.matches(RETIRE).count() != 2 {
        return Err("Restore both request retirement hooks".into());
    }
    Ok(source.replace(RETIRE, retirement))
}

fn transport(
    template: &str,
    shared: bool,
    normalized: bool,
    startup: bool,
) -> Result<String, String> {
    for marker in ["/*reply{*/", "/*}else{*/", "/*}reply*/"] {
        if template.matches(marker).count() != 4 {
            return Err(format!(
                "Restore the transport reply alternatives: {marker}"
            ));
        }
    }
    let (signature, referrer, send) = if shared {
        (
            "function fetchRequest(request,controller,forced,referrer)",
            ",referrer",
            "return ",
        )
    } else if startup {
        ("function sendRequest(entry,referrer)", ",referrer", "")
    } else {
        (
            "function carry(capability,request,controller,forced)",
            "",
            "",
        )
    };
    // Delivery failures belong to the delivery door, outside the fetch rejection path.
    let finish = if normalized && !shared {
        ".then(reply=>complete(capability,reply))"
    } else {
        ""
    };
    let options = format!("const options={{method:request.method,headers:request.headers,body:request.body||undefined,signal:controller.signal,redirect:'error',credentials:'omit'{referrer}}};if(request.method==='GET')options.cache=forced?'reload':'default';");
    let body = super::select_template(template.trim_end(), "reply", !normalized);
    let body = active::events::replace_once(&body, "/*request.options*/", &options)?;
    let body = active::events::replace_once(&body, "/*request.dispatch*/", send)?;
    let body = active::events::replace_once(&body, "/*request.finish*/", finish)?;
    let prepare = if startup {
        "const {capability,request,forced=false}=entry,controller=entry.controller=new AbortController();"
    } else {
        ""
    };
    Ok(format!("{signature}{{{prepare}{body}}}"))
}

#[test]
fn seeded_route_request_templates_refuse_missing_and_duplicate_hooks() {
    let template = include_str!("mutation.js");
    for anchor in [
        "/*request.factory*/",
        "/*request.encode*/",
        "/*request.transport*/",
        "/*request.startup*/",
        "/*request.grant*/",
        "/*request.send*/",
        "/*request.decode*/",
        "/*request.retire*/",
    ] {
        for seed in ["".to_owned(), anchor.repeat(2)] {
            assert!(
                wire_transport(&template.replacen(anchor, &seed, 1), true, None, true).is_err()
            );
        }
    }
    let template = include_str!("request-transport.js");
    for anchor in [
        "/*request.options*/",
        "/*request.dispatch*/",
        "/*request.finish*/",
        "/*reply{*/",
    ] {
        for seed in ["".to_owned(), anchor.repeat(2)] {
            assert!(transport(&template.replacen(anchor, &seed, 1), true, true, false).is_err());
        }
    }
    let template = include_str!("route-request-launch.js");
    for seed in ["", "/*work{*//*work{*/"] {
        assert!(launch_template(&template.replacen("/*work{*/", seed, 1), true).is_err());
    }
}

#[test]
fn either_order_of_a_state_and_route_gate_proves_the_other_document_closed() {
    let source = include_str!("../tests/route-requests/route-gate.contract");
    let original = r#"route.name == "detail" and query != "mute""#;
    assert_eq!(source.matches(original).count(), 1);
    for gate in [
        r#"enabled and route.name == "detail""#,
        r#"route.name == "detail" and enabled"#,
    ] {
        let source = source
            .replace(
                "  derive query = searchParam(route, \"q\")",
                "  state enabled = true",
            )
            .replace(original, gate);
        let temp = tempfile::tempdir().unwrap();
        let app = temp.path().join("app.contract");
        std::fs::write(&app, source).unwrap();
        let (plan, _) = contract::compile_path_mapped(&app).unwrap();
        let resource = &plan.resources[0];
        let code = plan.arg(resource.gate.iter().next().unwrap()).expr;
        assert_eq!(route_gate(&plan, "archive", code), Some(false), "{gate}");
        assert_eq!(route_gate(&plan, "detail", code), None, "{gate}");
    }
}

#[test]
#[ignore = "Publishes both modes and both request entry paths around the cold selection boundary"]
fn cold_transport_selection_agrees_across_publication_modes_at_the_boundary() {
    const SOURCE: &str = include_str!("../../apps/web-fixture/delivery-turn/startup/app.contract");
    let split = SOURCE
        .find("            if visit.name == \"other\" and marks != 0\n")
        .unwrap();
    let (shell, panels) = SOURCE.split_at(split);
    let sections: Vec<_> = panels.split_inclusive(" : `Marked ${marks}`)\n").collect();
    assert_eq!(sections.len(), 128);
    for (count, size, expected) in [(62, 1193, false), (63, 1211, true)] {
        let source = format!("{shell}{}", sections[..count].concat());
        let (_temp, mut request) = crate::regressions_tests::fixture(&source);
        let (plan, _) = contract::compile_path_mapped(&request.app.join("app.contract")).unwrap();
        assert_eq!(
            plan.nodes.len() + plan.bindings.len() + plan.regions.len() + plan.arms.len(),
            size
        );
        let selected = [false, true].map(|development| {
            request.development = development;
            request.out = request
                .out
                .with_file_name(if development { "dev" } else { "release" });
            let result = crate::build(&request);
            assert_eq!(result.exit_code, 0, "{development}: {:?}", result.findings);
            ["index.html", "routes/1.html", "other/index.html"].map(|file| {
                std::fs::read_to_string(request.out.join(file))
                    .unwrap()
                    .contains("function startupBoundary(activate)")
            })
        });
        eprintln!("{count} panels, {size} rows: {selected:?}");
        assert_eq!(
            selected,
            [[expected, expected, false]; 2],
            "{size} authored view rows"
        );
    }
}
