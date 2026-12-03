//! The request started by the document is handed to the first accepted turn.
use crate::{active, mutation, plan::Plan, regions, resource::quote, resource::sources};
use exact_plan::launch_set::{Launch as Term, LaunchSet};
use exact_plan::{RenderPolicy, TypeKind, Value};
use exact_runner::Runner;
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

/// Whether a resource may ask at the top route: one whose gate is not false there, a launch
/// row's or a refused resource's, or a refused resource whose gate the set could not read.
/// A gate is decided as the launch script decides it (`decide`).
pub(crate) fn initial_read(plan: &Plan, runner: &Runner<()>, set: &LaunchSet) -> bool {
    if plan.resources.is_empty() || !super::stateful(plan) {
        return false;
    }
    let Ok(Value::Record(entry)) = regions::top(plan, runner) else {
        return false;
    };
    let Some(name) = entry.get(1).and_then(Value::as_str) else {
        return false;
    };
    let route = (plan.routes.iter()).position(|row| !row.notfound && plan.str(row.name) == name);
    let own = route.map(|route| own_params(plan.route_table(), route));
    let open = |gate: &Term| decide(gate, own.as_deref(), name).1 != Some(Value::Bool(false));
    (set.refused.iter()).any(|(_, _, gate)| gate.as_ref().is_none_or(open))
        || set.rows.iter().any(|row| open(&row.gate))
}

/// The launch script of a document: the launch set's rows, each sent where its gate holds at
/// the URL, and none when it sends no row (LLP 1162.000 D4).
pub(crate) fn document(
    plan: &Plan,
    runner: &Runner<()>,
    set: &LaunchSet,
) -> Result<Launch, String> {
    // The paired lab check publishes the same fixture through the ordinary request path.
    #[cfg(debug_assertions)]
    if std::env::var_os("EXACT_ROUTE_REQUESTS_TEST_ORDINARY").is_some_and(|mode| mode == "1") {
        return Ok(Launch::default());
    }
    if plan.resources.is_empty()
        || plan.facts.cold_region.is_some()
        || !super::stateful(plan)
        || !super::enabled(plan)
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
    let Some(route) = (plan.routes.iter()).position(|row| entry_matches(plan, row, name)) else {
        return Ok(Launch::default());
    };
    let own = own_params(plan.route_table(), route);

    let draft = Plan::new(plan);
    let mut calls = String::new();
    let mut sources = BTreeSet::new();
    let mut formatters = Vec::new();
    let mut early = false;
    let mut reads_route = false;
    let mut compares = false;
    for row in &set.rows {
        let (gate, value) = decide(&row.gate, Some(&own), name);
        let prepare = match value {
            Some(Value::Bool(false)) => continue,
            Some(Value::Bool(true)) => None,
            _ => Some(format!("({})?", js(&gate))),
        };
        let index = (plan.resources.iter())
            .position(|r| plan.str(r.name) == row.resource)
            .ok_or("A launch row names a resource")?;
        let (source, fetch) = (plan.fetches.iter().enumerate())
            .find(|(_, f)| plan.str(plan.sources[f.source.0 as usize].name) == row.source)
            .ok_or("A launch row names a declared source")?;
        if sources::carried(plan, fetch)
            || plan.sources[fetch.source.0 as usize]
                .params
                .iter()
                .any(|param| {
                    plan.type_(plan.source_params[param.0 as usize].ty).kind != TypeKind::String
                })
        {
            return Ok(Launch::default());
        }
        // A declared source's `keep` is a native host's (LLP 1162.000 D2): the page asks as
        // it would without it.
        let selected = plan.resources[index].placeholder.is_none();
        let args: Vec<_> = row.args.iter().map(|(_, a)| js(a)).collect();
        let args = args.join(",");
        let call = if selected {
            format!("start({index},{source},[{args}])")
        } else if plan.facts.development {
            format!("void (work.prepared++,formatters[{source}]([{args}]))")
        } else {
            format!("void formatters[{source}]([{args}])")
        };
        if sources.insert(source) {
            formatters.push(format!("{source}:{}", mutation::request(&draft, fetch)?));
        }
        early |= selected;
        compares |= selected && !row.args.is_empty();
        reads_route |=
            prepare.is_some() || row.args.iter().any(|(_, a)| !matches!(a, Term::Literal(_)));
        match prepare {
            Some(guard) => calls.push_str(&format!("{guard}{call}:null,")),
            None => calls.push_str(&format!("{call},")),
        }
    }
    if !early {
        return Ok(Launch::default());
    }

    let helpers = draft.facts.expr_helpers.get().definitions(false, false)?;
    let boot = launch_template(
        include_str!("route-request-launch.js"),
        plan.facts.development,
        compares,
    )?;
    let (dev_cold, caught) = if plan.facts.development {
        ("||globalThis.exactSessionCold", "work.caught++")
    } else {
        ("", "")
    };
    // The launch script encodes arguments and shares its encoder, where the route table's URL
    // reading has none.
    let encoder = if super::prelude_encodes(plan) {
        ""
    } else {
        super::ROUTE_ENCODER.trim_end()
    };
    let definitions = super::url_prelude(plan) + encoder;
    let transport = transport(include_str!("request-transport.js"), true, true, false)?;
    let formatters = formatters.join(",");
    let name = quote(name);
    let top = if reads_route {
        format!(
            "const top=[,{name},entry.url,,paramNames.map(n=>entry.params[n])],routeTop=()=>top;"
        )
    } else {
        String::new()
    };
    let html = format!(
        "<script data-exact-route-requests>(()=>{{{definitions}{helpers}{transport}const encode=value=>urlEncode(String(value)),formatters={{{formatters}}},requestArgs=Symbol();{boot}if(entry?.row.name!=={name}{dev_cold}||!launchEntry||launchEntry.getState()?.router)return;{top}try{{for(const send of [{calls}])send?.();}}catch{{{caught}}}}})();</script>",
    );
    Ok(Launch { html, sources })
}

fn entry_matches(plan: &Plan, row: &exact_plan::RoutesRow, name: &str) -> bool {
    let exact_plan::RoutesRow {
        name: route,
        pattern: _,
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
        && matches!(render, RenderPolicy::Request | RenderPolicy::Client)
}

/// The places in the route table's parameter record of route `route`'s own path parameters,
/// each named as the router names them (`exact_route::Table::param_names`).
fn own_params(table: &exact_route::Table, route: usize) -> Vec<u16> {
    let names = table.param_names();
    let own = exact_route::Table {
        routes: vec![table.routes[route].clone()],
    };
    (own.param_names().iter())
        .filter_map(|n| names.iter().position(|m| m == n).map(|k| k as u16))
        .collect()
}

/// A gate at a document whose top route is `name`, holding the parameters `own` where it is a
/// route of the table: the gate folded there (`on_route`) and its value (`at`). The launch script
/// and the choice of the startup boundary both decide by it (LLP 1162.000 D4).
fn decide(gate: &Term, own: Option<&[u16]>, name: &str) -> (Term, Option<Value>) {
    let gate = own.map_or_else(|| gate.clone(), |own| on_route(gate, own));
    let value = at(&gate, name, &mut vec![]);
    (gate, value)
}

/// `t` at a URL whose route holds the parameters `own`: each is a nonempty path segment there,
/// so a test of one against "" is false, and the router makes every other parameter "".
fn on_route(t: &Term, own: &[u16]) -> Term {
    let empty = |t: &Term| matches!(t, Term::Literal(v) if v.as_str() == Some(""));
    let fold = |t: &Term| Box::new(on_route(t, own));
    match t {
        Term::Eq(a, b) => match (on_route(a, own), on_route(b, own)) {
            (Term::Param(k), e) | (e, Term::Param(k)) if own.contains(&k) && empty(&e) => {
                Term::Literal(Value::Bool(false))
            }
            (a, b) => Term::Eq(Box::new(a), Box::new(b)),
        },
        Term::Param(k) if !own.contains(k) => Term::Literal(Value::str("")),
        Term::Not(a) => Term::Not(fold(a)),
        Term::If(c, a, b) => Term::If(fold(c), fold(a), fold(b)),
        t => t.clone(),
    }
}

/// `t`'s value at a URL whose top route is `name`, where that decides it; a branch it does not
/// decide holds its condition in each way, as the machine's local does, through its negations.
fn at<'t>(t: &'t Term, name: &str, held: &mut Vec<(&'t Term, bool)>) -> Option<Value> {
    if let Some((_, b)) = held.iter().find(|(c, _)| *c == t) {
        return Some(Value::Bool(*b));
    }
    match t {
        Term::Literal(v) => Some(v.clone()),
        Term::RouteName => Some(Value::str(name)),
        Term::Param(_) | Term::Query(_) => None,
        Term::Eq(a, b) => Some(Value::Bool(at(a, name, held)? == at(b, name, held)?)),
        Term::Not(a) => match at(a, name, held)? {
            Value::Bool(b) => Some(Value::Bool(!b)),
            _ => None,
        },
        Term::If(c, a, b) => match at(c, name, held) {
            Some(Value::Bool(c)) => at(if c { a } else { b }, name, held),
            _ => {
                let (mut c, mut way) = (&**c, true);
                while let Term::Not(n) = c {
                    (c, way) = (&**n, !way);
                }
                held.push((c, way));
                let a = at(a, name, held);
                held.last_mut()?.1 = !way;
                let b = at(b, name, held);
                held.pop();
                Some(a?).filter(|a| Some(a) == b.as_ref())
            }
        },
    }
}

/// `t` as script over the launch script's `routeTop()`, spelled as the engine's lowering
/// spells it.
fn js(t: &Term) -> String {
    match t {
        Term::Literal(Value::Number(n)) if n.is_sign_negative() => format!("({n})"),
        Term::Literal(Value::Number(n)) => n.to_string(),
        Term::Literal(Value::Bool(b)) => b.to_string(),
        Term::Literal(v) => quote(v.as_str().unwrap_or_default()),
        Term::RouteName => "routeTop()[1]".into(),
        Term::Param(k) => format!("routeTop()[4][{k}]"),
        Term::Query(q) => format!("(new Map(routeTop()[2].split('?')[1]?.split('&').map(p=>p.split('=').map(decodeURIComponent))||[]).get({})||'')", quote(q)),
        Term::Eq(a, b) => format!("({}==={})", js(a), js(b)),
        Term::Not(t) => match &**t {
            Term::Eq(a, b) => format!("({}!=={})", js(a), js(b)),
            t => format!("(!{})", js(t)),
        },
        Term::If(c, a, b) => format!("({}?{}:{})", js(c), js(a), js(b)),
    }
}

/// The launch boot, with its development work counts and its comparison of a held request's
/// arguments where a row it sends has any.
fn launch_template(template: &str, development: bool, compares: bool) -> Result<String, String> {
    for (marker, count) in [
        ("/*work{*/", 8),
        ("/*}work*/", 8),
        ("/*args{*/", 2),
        ("/*}args*/", 2),
    ]
    .into_iter()
    .chain([("/*}else{*/", 10)])
    {
        if template.matches(marker).count() != count {
            return Err(format!("Restore the launch alternatives: {marker}"));
        }
    }
    let template = super::select_template(template, "work", development);
    Ok(super::select_template(&template, "args", compares)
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
        crate::control::admission::writer();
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
        crate::control::admission::writer();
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
    // A replacement keeps the entry's key: `take` adopts only at the URL the launch read.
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
    for (marker, seed) in [
        ("/*work{*/", ""),
        ("/*work{*/", "/*work{*//*work{*/"),
        ("/*args{*/", ""),
    ] {
        assert!(launch_template(&template.replacen(marker, seed, 1), true, true).is_err());
    }
}

#[cfg(test)]
fn gates_close_on_the_other_route(at: impl Fn(&Term, &str) -> Option<Value>) -> Result<(), String> {
    let source = include_str!("../tests/route-requests/route-gate.contract");
    let original = r#"route.name == "detail" and query != "mute""#;
    assert_eq!(source.matches(original).count(), 1);
    for gate in [original, r#"query != "mute" and route.name == "detail""#] {
        let temp = tempfile::tempdir().unwrap();
        let app = temp.path().join("app.contract");
        std::fs::write(&app, source.replace(original, gate)).unwrap();
        let (plan, _) = contract::compile_path_mapped(&app).unwrap();
        let set = LaunchSet::<String>::derive(&plan);
        let [row] = &set.rows[..] else {
            panic!("{gate}: {set:?}")
        };
        let decided = [at(&row.gate, "archive"), at(&row.gate, "detail")];
        if decided != [Some(Value::Bool(false)), None] {
            return Err(format!("{gate}: {decided:?}"));
        }
    }
    Ok(())
}

#[test]
fn either_order_of_a_query_and_route_gate_is_closed_on_the_other_route() {
    gates_close_on_the_other_route(|t, name| at(t, name, &mut vec![])).unwrap();
    // Seed: a branch the URL does not decide forgets its condition in each way.
    let forgetful = |t: &Term, name: &str| match t {
        Term::If(c, a, b) if at(c, name, &mut vec![]).is_none() => {
            let (a, b) = (at(a, name, &mut vec![])?, at(b, name, &mut vec![])?);
            (a == b).then_some(a)
        }
        t => at(t, name, &mut vec![]),
    };
    assert!(gates_close_on_the_other_route(forgetful).is_err());
}

#[cfg(test)]
type Own = fn(&exact_route::Table, usize) -> Vec<u16>;

#[cfg(test)]
fn notes_detail_gate(own: Own) {
    let app = concat!(env!("CARGO_MANIFEST_DIR"), "/../apps/notes/app.contract");
    let (plan, _) = contract::compile_path_mapped(std::path::Path::new(app)).unwrap();
    let set = LaunchSet::<String>::derive(&plan);
    let row = set
        .rows
        .iter()
        .find(|row| row.resource == "detail")
        .unwrap();
    let draft = Plan::new(&plan);
    let route = |find: &dyn Fn(&exact_plan::RoutesRow) -> bool| {
        own(
            draft.route_table(),
            plan.routes.iter().position(find).unwrap(),
        )
    };
    let decided = ["notes", "note"].map(|name| {
        let own = route(&|r| plan.str(r.name) == name);
        at(&on_route(&row.gate, &own), name, &mut vec![])
    });
    assert_eq!(decided, [Some(Value::Bool(false)), Some(Value::Bool(true))]);
    // `isOpen` without its route test is closed at `/`: that route binds no `id`, which the
    // router makes "" at every URL it matches there.
    let bare = match &row.gate {
        Term::If(_, open, _) => &**open,
        gate => panic!("{gate:?}"),
    };
    let own = route(&|r| plan.str(r.pattern) == "/");
    let closed = Some(Value::Bool(false));
    assert_eq!(at(&on_route(bare, &own), "notes", &mut vec![]), closed);
}

#[test]
fn a_document_whose_rows_never_open_publishes_no_launch_script() {
    let source = r#"routes nav
  tab list "/"
    detail "/items/:id"
  tab other "/other"
shape Reply
  value: string
source item(id: string) as shape Reply
  url "https://requests.example/api/item/{id}"
component App
  derive route = top(nav)
  resource answer = item(route.params.id) when route.params.id != "" as shape Reply else empty()
  action follow(url: string)
    nav = go(nav, url)
  action leave
    nav = back(nav)
  view
    main navigationKey=`${route.id}` navigate=follow
      for tab in nav.tabs key=tab.name
        for visit in tab.stack key=visit.id
          column navigationKey=`${visit.id}`
            if visit.name == "list"
              link href="/items/7" testId="item-link"
                text "Open detail"
            if visit.name == "detail"
              button press=leave testId="back"
                text "Back"
              text answer.value testId="answer"
"#;
    let (_temp, mut request) = crate::regressions_tests::fixture(source);
    for development in [false, true] {
        request.development = development;
        request.out = request
            .out
            .with_file_name(["release", "dev"][development as usize]);
        let result = crate::build(&request);
        assert_eq!(result.exit_code, 0, "{:?}", result.findings);
        let mut launches = vec![];
        for file in walkdir(&request.out) {
            let html = std::fs::read_to_string(&file).unwrap();
            if let Some((_, script)) = html.split_once("<script data-exact-route-requests>") {
                launches.extend(
                    ["list", "detail", "other"]
                        .into_iter()
                        .filter(|name| script.contains(&format!("row.name!=={}", quote(name)))),
                );
            }
        }
        assert_eq!(launches, ["detail"], "development {development}");
    }
}

/// `route.params.id == route.params.slug` at `/items/:id`, where `slug` is unbound and so "":
/// the route's own `id` is never empty, so the comparison is false there.
#[test]
fn a_comparison_with_an_unbound_parameter_folds_on_the_route() {
    let gate = Term::Eq(Box::new(Term::Param(0)), Box::new(Term::Param(1)));
    let decided = [&[0][..], &[1], &[]].map(|own| decide(&gate, Some(own), "items").1);
    let closed = Some(Value::Bool(false));
    assert_eq!(decided, [closed.clone(), closed, Some(Value::Bool(true))]);
}

#[cfg(test)]
fn second_route_places(own: Own) {
    let route = |name: &str, pattern: &str, notfound| exact_route::Route {
        name: name.into(),
        pattern: pattern.into(),
        parent: None,
        tab: false,
        notfound,
    };
    let table = exact_route::Table {
        routes: vec![
            route("missing", "", true),
            route("pair", "/pair/:a/:b", false),
            route("swap", "/swap/:c/:a", false),
        ],
    };
    assert_eq!(own(&table, 2), [2, 0]);
}

#[test]
fn a_route_decides_a_test_of_its_own_path_parameter() {
    notes_detail_gate(own_params);
    second_route_places(own_params);
    // Seeds: every parameter of the table taken as the route's own; the route's parameters
    // placed in its own pattern's order rather than the table's.
    let every: Own = |_, _| (0..8).collect();
    assert!(std::panic::catch_unwind(|| notes_detail_gate(every)).is_err());
    let pattern: Own = |table, route| {
        let own = exact_route::Table {
            routes: vec![table.routes[route].clone()],
        };
        (0..own.param_names().len() as u16).collect()
    };
    assert!(std::panic::catch_unwind(|| second_route_places(pattern)).is_err());
}

#[cfg(test)]
fn an_or_gate_is_open_on_its_route(
    at: impl Fn(&Term, &str) -> Option<Value>,
) -> Result<(), String> {
    let source = include_str!("../tests/route-requests/route-gate.contract");
    let original = r#"route.name == "detail" and query != "mute""#;
    let mut published = 0;
    for gate in [
        r#"query == "a" or route.name == "detail""#,
        r#"route.name == "detail" or query == "a""#,
    ] {
        let source = source.replace(original, gate);
        let (temp, mut request) = crate::regressions_tests::fixture(&source);
        let (plan, _) = contract::compile_path_mapped(&request.app.join("app.contract")).unwrap();
        let set = LaunchSet::<String>::derive(&plan);
        let [row] = &set.rows[..] else {
            panic!("{gate}: {set:?}")
        };
        let decided = [at(&row.gate, "archive"), at(&row.gate, "detail")];
        if decided != [None, Some(Value::Bool(true))] {
            return Err(format!("{gate}: {decided:?}"));
        }
        // The published call at the detail route is unguarded, as the decided gate is.
        request.development = false;
        let result = crate::build(&request);
        assert_eq!(result.exit_code, 0, "{gate}: {:?}", result.findings);
        for file in walkdir(&request.out) {
            let html = std::fs::read_to_string(&file).unwrap();
            let Some((_, script)) = html.split_once("<script data-exact-route-requests>") else {
                continue;
            };
            if !script.contains(r#"row.name!=="detail""#) {
                continue;
            }
            let calls = script.split_once("for(const send of [").unwrap().1;
            let calls = calls.split_once("])send?.()").unwrap().0;
            assert!(
                calls.starts_with("start(") && !calls.contains('?'),
                "{gate}: {calls}"
            );
            published += 1;
        }
        drop(temp);
    }
    assert_eq!(published, 2, "one launch script per order");
    Ok(())
}

#[cfg(test)]
fn walkdir(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut files = vec![];
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files.extend(walkdir(&path));
        } else if path.extension().is_some_and(|e| e == "html") {
            files.push(path);
        }
    }
    files
}

#[test]
fn an_or_gate_holds_its_negated_condition_in_its_other_way() {
    an_or_gate_is_open_on_its_route(|t, name| at(t, name, &mut vec![])).unwrap();
    // Seed: a branch holds its condition as written, and not what its negation implies.
    let literal = |t: &Term, name: &str| match t {
        Term::If(c, a, b) if at(c, name, &mut vec![]).is_none() => {
            let a = at(a, name, &mut vec![(&**c, true)])?;
            (Some(&a) == at(b, name, &mut vec![(&**c, false)]).as_ref()).then_some(a)
        }
        t => at(t, name, &mut vec![]),
    };
    assert!(an_or_gate_is_open_on_its_route(literal).is_err());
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
