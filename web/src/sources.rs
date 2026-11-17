//! Source row kinds and their wire forms. Expressions already lower lists and
//! records; decoding adds JSON shape validation and declared-field projection.
use super::{quote, transactional, Checked};
use crate::plan::Plan;
use exact_plan::{TypeKind, TypesId};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Form {
    Scalar(&'static str),
    Option,
    List,
    Record,
    Refused(&'static str),
}
pub(crate) const fn form(kind: TypeKind) -> Form {
    match kind {
        TypeKind::Number => Form::Scalar("number"),
        TypeKind::Bool => Form::Scalar("boolean"),
        TypeKind::String => Form::Scalar("string"),
        TypeKind::Option => Form::Option,
        TypeKind::List => Form::List,
        TypeKind::Record => Form::Record,
        TypeKind::Unit => {
            Form::Refused("resource unit needs an authored field and expression representation")
        }
    }
}
/// The richer source family links its validator only where reached. Scalar
/// list pages retain their established wire path and delivered closure.
pub(crate) fn extended(plan: &Plan) -> bool {
    fn rich(plan: &Plan, ty: TypesId) -> bool {
        let t = plan.type_(ty);
        match form(t.kind) {
            Form::Option | Form::Scalar("boolean") => true,
            Form::List => t.elem.is_some_and(|e| rich(plan, e)),
            Form::Record => t
                .fields
                .iter()
                .any(|f| rich(plan, plan.fields[f.0 as usize].ty)),
            _ => false,
        }
    }
    request_helpers(plan)
        || plan.resources.iter().any(|r| {
            rich(plan, r.ty)
                || (transactional(plan)
                    && !crate::routes::enabled(plan)
                    && plan.type_(r.ty).kind == TypeKind::Record)
        })
        || plan.mutations.iter().any(|m| rich(plan, m.ty))
        || plan.fetches.iter().any(|f| !plan.str(f.pointer).is_empty())
}
pub(crate) fn decode(plan: &Plan, ty: TypesId, value: &str) -> Checked<String> {
    fn at(plan: &Plan, ty: TypesId, value: &str, depth: usize, strict: bool) -> Checked<String> {
        if depth > 64 {
            return Err("a shape nests deeper than 64".into());
        }
        let row = plan.type_(ty);
        let child = |ty, v: &str| at(plan, ty, v, depth + 1, strict);
        Ok(match form(row.kind) {
            Form::Scalar(t) => format!(
                "{}({value},'{}')",
                if strict { "$scalar" } else { "scalar" },
                t
            ),
            Form::Option => {
                let elem = row.elem.ok_or("option element")?;
                if plan.type_(elem).kind == TypeKind::Option {
                    return Err("resource nested option needs a tagged representation".into());
                }
                format!("({value}==null?null:{})", child(elem, value)?)
            }
            Form::List => format!(
                "{}({value}).map(v=>{})",
                if strict { "$array" } else { "array" },
                child(row.elem.ok_or("list element")?, "v")?
            ),
            Form::Record => {
                let fields = row
                    .fields
                    .iter()
                    .map(|id| {
                        let f = &plan.fields[id.0 as usize];
                        let name = quote(plan.str(f.name));
                        if strict {
                            Ok(format!(
                                "[{},v=>{},{}]",
                                name,
                                child(f.ty, "v")?,
                                plan.type_(f.ty).kind == TypeKind::Option
                            ))
                        } else if transactional(plan) {
                            Ok(format!("field({value},{name},v=>{})", child(f.ty, "v")?))
                        } else {
                            child(f.ty, &format!("{value}[{name}]"))
                        }
                    })
                    .collect::<Checked<Vec<_>>>()?
                    .join(",");
                if strict {
                    format!("$record({value},[{fields}])")
                } else {
                    format!("[{fields}]")
                }
            }
            Form::Refused(why) => return Err(why.into()),
        })
    }
    at(plan, ty, value, 0, extended(plan))
}
pub(crate) fn selected(plan: &Plan, pointer: exact_plan::StrId, value: &str) -> String {
    let pointer = plan.str(pointer);
    if pointer.is_empty() {
        value.into()
    } else {
        format!("$pointer({value},{})", quote(pointer))
    }
}
const HELPERS: &str = "function $kind(v){return v===null?'null':Array.isArray(v)?'an array':({boolean:'a bool',number:'a number',string:'a string',object:'an object'})[typeof v]}function $scalar(v,t){if(typeof v!==t)throw Error('expected '+({boolean:'a bool',number:'a number',string:'a string'})[t]+', got '+$kind(v));if(t==='number'&&!Number.isFinite(v))throw Error('a number out of range');return v}function $array(v){if(!Array.isArray(v))throw Error('expected an array, got '+$kind(v));return v}function $record(v,fields){if(!v||typeof v!=='object'||Array.isArray(v))throw Error('expected an object, got '+$kind(v));return fields.map(([n,f,o])=>{if(!Object.hasOwn(v,n)){if(o)return null;throw Error('field `'+n+'` is missing')}try{return f(v[n])}catch(e){throw Error('field `'+n+'`: '+e.message)}})}function $pointer(v,p){for(const t of p.slice(1).split('/')){const k=t.replaceAll('~1','/').replaceAll('~0','~');if(v===null||typeof v!=='object'||!Object.hasOwn(v,k)||(Array.isArray(v)&&! /^(0|[1-9][0-9]*)$/.test(k)))throw Error('the reply has nothing at `'+p+'`');v=v[k]}return v}";

pub(crate) fn helpers(plan: &Plan) -> String {
    let requests = if request_helpers(plan) {
        REQUEST_HELPERS
    } else {
        ""
    };
    let decode = if plan.fetches.iter().any(|f| !plan.str(f.pointer).is_empty()) {
        HELPERS
    } else {
        HELPERS.split_once("function $pointer").unwrap().0
    };
    format!("{decode}{requests}")
}

const APPLY_FAILURE: &str = "function failedTurn(apply){apply({failure:['error',turn.error.message,'']})();sync();try{gates();prepared=view();commitView();release()}catch(cause){console.error(cause)}return verdict='Accepted'}";

/// Hooks must still name the runtime they extend; a missing hook refuses the build.
fn spent(plan: &Plan, mut runtime: String, reuse: bool) -> Checked<String> {
    let release = if crate::admission::clock::enabled(plan) && reuse {
        (
            "tick(timing);release();scan(true);verdict='Accepted';",
            "scan(true);schedule();tick(timing);release();verdict='Accepted';",
        )
    } else {
        (
            "release();scan(true);verdict='Accepted';",
            "scan(true);schedule();release();verdict='Accepted';",
        )
    };
    for (from, to) in [
        release,
        (
            "forced.clear();scan(false);verdict=",
            if plan
                .mutations
                .iter()
                .any(|m| m.mode == exact_plan::MutationMode::Queue && m.then.is_some())
            {
                "forced.clear();scan(false);schedule();verdict="
            } else {
                "forced.clear();verdict="
            },
        ),
        ("}schedule();return verdict;", "}return verdict;"),
        (
            "turn(apply({failure:['error',turn.error.message,'']}))",
            if reuse {
                "failedTurn(apply)"
            } else {
                "failedTurn(entry,turn.error)"
            },
        ),
    ] {
        if runtime.matches(from).count() != 1 {
            return Err(format!(
                "source runtime hook must match exactly once: {from}"
            ));
        }
        runtime = runtime.replace(from, to);
    }
    runtime.push_str(if reuse {APPLY_FAILURE}else{"function failedTurn(entry,error){const row=entry.mutation===undefined?resources[entry.resource]:mutations[entry.mutation];if(entry.mutation===undefined){row.active=null;row.failed=true}else row.active=row.active.filter(e=>e!==entry);row.pending=!!row.active?.length;row.failure=['error',error.message,''];try{prepared=view();commitView()}catch(cause){console.error(cause)}return verdict='CommitRefused'}"});
    Ok(runtime)
}

pub(crate) fn wire(plan: &Plan, mut runtime: String) -> Checked<String> {
    if keyed(plan) {
        let start = runtime
            .find("function gates(){")
            .ok_or("keyed resource gates hook absent")?;
        let end = runtime
            .find("function commitView(){")
            .ok_or("keyed resource commit hook absent")?;
        for hook in ["function gates(){", "function commitView(){"] {
            if runtime.matches(hook).count() != 1 {
                return Err(format!(
                    "keyed resource hook must match exactly once: {hook}"
                ));
            }
        }
        runtime.replace_range(start..end, include_str!("sources-keyed.js"));
    }
    if !extended(plan) {
        return spent(plan, runtime, true);
    }
    runtime = spent(plan, runtime, request_helpers(plan) || keyed(plan))?;
    for anchor in ["function scalar(", "function snapshot("] {
        if runtime.matches(anchor).count() != 1 {
            return Err(format!(
                "source runtime hook must match exactly once: {anchor}"
            ));
        }
    }
    let start = runtime
        .find("function scalar(")
        .ok_or("source scalar validator hook absent")?;
    let end = runtime
        .find("function snapshot(")
        .ok_or("source snapshot hook absent")?;
    runtime.replace_range(start..end, "");
    // A transport handles transport errors. A delivery defect is never recast as a network reply.
    let from = ".then(async response=>complete(capability,{status:response.status,body:await response.text()})).catch(error=>complete(capability,{kind:error.name==='AbortError'?'Refused':error.name==='TimeoutError'?'Timeout':'Network',message:error.message}));";
    let to = ".then(async response=>({status:response.status,body:await response.text()})).catch(error=>({kind:error.name==='AbortError'?'Refused':error.name==='TimeoutError'?'Timeout':'Network',message:error.message})).then(reply=>complete(capability,reply));";
    if runtime.matches(from).count() != 1 {
        return Err("source transport delivery hook must match exactly once".into());
    }
    runtime = runtime.replace(from, to);

    if plan.fetches.iter().any(|f| !plan.str(f.pointer).is_empty()) {
        let pointers = plan
            .fetches
            .iter()
            .map(|f| quote(plan.str(f.pointer)))
            .collect::<Vec<_>>()
            .join(",");
        runtime = format!("const sourcePointers=[{pointers}];{runtime}");
        let from = "row.decode(parsed)";
        if runtime.matches(from).count() != 1 {
            return Err("source pointer reply hook must match exactly once".into());
        }
        runtime=runtime.replace(from,"row.decode(entry.mutation===undefined||!sourcePointers[entry.source]?parsed:$pointer(parsed,sourcePointers[entry.source]))");
    }
    Ok(runtime)
}

#[cfg(test)]
mod tests {
    #[test]
    fn seeded_keyed_resource_hooks_require_exactly_one_anchor() {
        let plan = contract::compile(include_str!(
            "../../apps/web-fixture/src3-items/app.contract"
        ))
        .unwrap();
        let plan = crate::plan::Plan::new(&plan);
        let runtime = include_str!("mutation.js");
        assert!(super::wire(&plan, runtime.into()).is_ok());
        for anchor in ["function gates(){", "function commitView(){"] {
            for replacement in [String::new(), anchor.repeat(2)] {
                assert!(super::wire(&plan, runtime.replace(anchor, &replacement)).is_err());
            }
        }
    }
    #[test]
    fn seeded_source_runtime_hooks_refuse_missing_text() {
        let plan =
            contract::compile(include_str!("../../apps/web-fixture/sources/app.contract")).unwrap();
        let plan = crate::plan::Plan::new(&plan);
        let runtime = include_str!("mutation.js");
        assert!(super::wire(&plan, runtime.into()).is_ok());
        for hook in [
            "release();scan(true);verdict='Accepted';",
            "forced.clear();scan(false);verdict=",
            "}schedule();return verdict;",
            "turn(apply({failure:['error',turn.error.message,'']}))",
            "function scalar(",
            "function snapshot(",
            ".then(async response=>complete(capability,",
        ] {
            assert!(runtime.contains(hook));
            assert!(
                super::wire(&plan, runtime.replace(hook, "missing")).is_err(),
                "{hook}"
            );
        }
    }
}

/// Every request carrier has one admission row. Secrets require a session store.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Carrier {
    Method,
    ConstantHeader,
    ArgumentHeader,
    SecretHeader,
    EmptyBody,
    JsonBody,
    GraphqlBody,
    Pointer,
}
pub(crate) fn carrier(row: Carrier) -> Result<(), &'static str> {
    match row {
        Carrier::Method
        | Carrier::ConstantHeader
        | Carrier::ArgumentHeader
        | Carrier::EmptyBody
        | Carrier::JsonBody
        | Carrier::Pointer => Ok(()),
        Carrier::SecretHeader => Err(
            "source secret header needs a session secret store; use a public header or a server endpoint",
        ),
        Carrier::GraphqlBody => Err(
            "source GraphQL body needs its error-envelope decoder; use body json with a declared query argument",
        ),
    }
}
/// Established scalar string/bool requests keep their delivered closure.
pub(crate) fn carried(plan: &Plan, f: &exact_plan::FetchesRow) -> bool {
    let params: Vec<_> = plan.fetch_parts(f.params).map(|(n, _)| n).collect();
    !f.headers.is_empty()
        || !plan.str(f.pointer).is_empty()
        || !matches!(plan.str(f.body), "" | "json")
        || (!plan.str(f.body).is_empty()
            && (params.windows(2).any(|w| w[0] > w[1])
                || plan.sources[f.source.0 as usize].params.iter().any(|p| {
                    !matches!(
                        plan.type_(plan.source_params[p.0 as usize].ty).kind,
                        TypeKind::String | TypeKind::Bool
                    )
                })))
}
fn request_helpers(plan: &Plan) -> bool {
    plan.fetches
        .iter()
        .any(|f| carried(plan, f) || (!transactional(plan) && !plan.str(f.body).is_empty()))
}
fn template(text: &str, names: &[&str], url: bool) -> Checked<String> {
    let mut rest = text;
    let mut parts = vec![];
    while let Some(at) = rest.find('{') {
        parts.push(quote(&rest[..at]));
        let end = rest[at..]
            .find('}')
            .ok_or("source template closing brace")?
            + at;
        let name = &rest[at + 1..end];
        if name.starts_with("secret:") {
            carrier(Carrier::SecretHeader)?;
        }
        let i = names
            .iter()
            .position(|n| *n == name)
            .ok_or("source template parameter")?;
        parts.push(format!(
            "{}(args[{i}])",
            if url { "$encode" } else { "String" }
        ));
        rest = &rest[end + 1..];
    }
    parts.push(quote(rest));
    Ok(parts.join("+"))
}
fn member(name: &str) -> String {
    quote(&(serde_json::to_string(name).unwrap() + ":"))
}

/// JSON text, rather than an intermediate object: sorted keys also stay sorted
/// for integer-looking names, and every engine number remains a float on the wire.
fn encode(plan: &Plan, ty: TypesId, v: &str, depth: usize) -> Checked<String> {
    if depth > 64 {
        return Err("source argument shape nests deeper than 64".into());
    }
    let row = plan.type_(ty);
    Ok(match form(row.kind) {
        Form::Scalar("number") => format!("$jsonNumber({v})"),
        Form::Scalar("string") => format!("JSON.stringify({v})"),
        Form::Scalar(_) => format!("String({v})"),
        Form::Option => {
            let elem = row.elem.ok_or("option element")?;
            if plan.type_(elem).kind == TypeKind::Option {
                return Err("source nested option needs a tagged representation".into());
            }
            format!("({v}==null?'null':{})", encode(plan, elem, v, depth + 1)?)
        }
        Form::List => format!(
            "'['+{v}.map(v=>{}).join(',')+']'",
            encode(plan, row.elem.ok_or("list element")?, "v", depth + 1)?
        ),
        Form::Record => {
            let mut fields: Vec<_> = row
                .fields
                .iter()
                .enumerate()
                .map(|(i, id)| {
                    (
                        plan.str(plan.fields[id.0 as usize].name),
                        i,
                        plan.fields[id.0 as usize].ty,
                    )
                })
                .collect();
            fields.sort_by_key(|(n, ..)| *n);
            let fields = fields
                .into_iter()
                .map(|(n, i, t)| {
                    Ok(format!(
                        "{}+{}",
                        member(n),
                        encode(plan, t, &format!("{v}[{i}]"), depth + 1)?
                    ))
                })
                .collect::<Checked<Vec<_>>>()?;
            format!(
                "'{{'+{}+'}}'",
                if fields.is_empty() {
                    "''".into()
                } else {
                    fields.join("+','+")
                }
            )
        }
        Form::Refused(why) => return Err(why.into()),
    })
}
const REQUEST_HELPERS: &str = "const $encode=v=>encodeURIComponent(String(v)).replace(/[!'()*]/g,c=>'%'+c.charCodeAt(0).toString(16).toUpperCase());function $jsonNumber(n){if(!Number.isFinite(n))throw Error('source argument is not finite');if(Object.is(n,-0))return '-0.0';const a=Math.abs(n),s=a!==0&&(a<1e-5||a>=1e16)?n.toExponential():String(n);return /[.e]/.test(s)?s:s+'.0'}function $headers(h){for(const [n,v]of h)if(/[\\r\\n\\0]/.test(v))throw Error('the header `'+n+'` would have a line break');return h}";

pub(crate) fn request(plan: &Plan, f: &exact_plan::FetchesRow) -> Checked<String> {
    let exact_plan::FetchesRow {
        source,
        method,
        url,
        origin: _,
        params,
        headers,
        body,
        document: _,
        pointer,
    } = *f;
    carrier(Carrier::Method)?;
    carrier(Carrier::Pointer)?;
    let names: Vec<_> = plan.fetch_parts(params).map(|(n, _)| n).collect();
    let body_kind = match plan.str(body) {
        "" => Carrier::EmptyBody,
        "json" => Carrier::JsonBody,
        "graphql" => Carrier::GraphqlBody,
        _ => return Err("source body kind is unknown; use json".into()),
    };
    carrier(body_kind)?;
    let _ = pointer;
    let mut hs = vec![];
    for (n, v) in plan.fetch_parts(headers) {
        carrier(if v.contains("{secret:") {
            Carrier::SecretHeader
        } else if v.contains('{') {
            Carrier::ArgumentHeader
        } else {
            Carrier::ConstantHeader
        })?;
        hs.push((n.to_string(), template(v, &names, false)?));
    }
    if !hs.iter().any(|(n, _)| n.eq_ignore_ascii_case("accept")) {
        hs.push(("Accept".into(), quote("application/json")));
    }
    if !plan.str(body).is_empty()
        && !hs
            .iter()
            .any(|(n, _)| n.eq_ignore_ascii_case("content-type"))
    {
        hs.push(("Content-Type".into(), quote("application/json")));
    }
    let headers = hs
        .into_iter()
        .map(|(n, v)| format!("[{},{}]", quote(&n), v))
        .collect::<Vec<_>>()
        .join(",");
    let signature = &plan.sources[source.0 as usize];
    let mut fields = names
        .iter()
        .enumerate()
        .map(|(i, n)| (*n, i))
        .collect::<Vec<_>>();
    fields.sort_by_key(|(n, _)| *n);
    let body = if plan.str(body).is_empty() {
        "''".into()
    } else {
        let fields = fields
            .into_iter()
            .map(|(n, i)| {
                Ok(format!(
                    "{}+{}",
                    member(n),
                    encode(
                        plan,
                        plan.source_params[signature.params.start as usize + i].ty,
                        &format!("args[{i}]"),
                        0
                    )?
                ))
            })
            .collect::<Checked<Vec<_>>>()?;
        format!(
            "'{{'+{}+'}}'",
            if fields.is_empty() {
                "''".into()
            } else {
                fields.join("+','+")
            }
        )
    };
    Ok(format!(
        "args=>({{method:{},url:{},body:{body},headers:$headers([{headers}])}})",
        quote(plan.str(method)),
        template(plan.str(url), &names, true)?
    ))
}

pub(crate) fn constant(plan: &Plan, slot: &exact_plan::SlotsRow) -> bool {
    use exact_plan::Opcode::*;
    exact_runner::vm::instructions(plan.code(slot.init)).all(|i| {
        i.is_ok_and(|i| {
            matches!(
                i.op,
                Bool | Number
                    | Str
                    | None
                    | Some
                    | List
                    | Record
                    | Unit
                    | Return
                    | BindLocal
                    | LoadLocal
                    | DropLocal
                    | Field
            )
        })
    })
}
pub(crate) fn delayed(plan: &Plan, slot: &exact_plan::SlotsRow) -> bool {
    (slot.owner.is_some() || slot.late) && !constant(plan, slot)
}
pub(crate) fn state(plan: &Plan, slot: &exact_plan::SlotsRow) -> Checked<()> {
    use exact_plan::Opcode::*;
    if slot.persist {
        return Err(
            "source persisted state needs a session persistence carrier; remove persist".into(),
        );
    }
    let index = plan
        .slots
        .iter()
        .position(|s| s.name == slot.name)
        .ok_or("initializer slot is absent")?;
    for instruction in exact_runner::vm::instructions(plan.code(slot.init)) {
        let i = instruction.map_err(|e| format!("source state initializer instruction: {e:?}"))?;
        let allowed = match i.op {
            LoadSlot => {
                ((slot.late || slot.owner.is_some())
                    && plan.slots[i.args[0] as usize].owner.is_none()
                    && !plan.slots[i.args[0] as usize].late)
                    || i.args[0] < index as u64
                    || plan.router.is_some_and(|r| r.0 as u64 == i.args[0])
            }
            LoadResource => slot.owner.is_some() || slot.late,
            LoadItem | LoadBound | LoadIndex => slot.owner.is_some(),
            StoreSlot | Refresh | Send | Command | NativeProps | PendingMutation
            | FailedMutation | FailureMutation => false,
            Call => exact_plan::Stdlib::from_wire(i.args[0] as u8).is_some_and(|f| {
                matches!(
                    crate::expr::function(f),
                    crate::expr::Disposition::Lowered(_) | crate::expr::Disposition::Elsewhere(_)
                )
            }),
            op => matches!(
                crate::expr::opcode(op),
                crate::expr::Disposition::Lowered(_)
            ),
        };
        if !allowed {
            let read = match i.op {
                LoadSlot => format!(
                    "reads state `{}`",
                    plan.str(plan.slots[i.args[0] as usize].name)
                ),
                LoadResource => format!(
                    "reads source `{}`",
                    plan.str(plan.resources[i.args[0] as usize].source)
                ),
                op => format!("uses {op:?}"),
            };
            return Err(format!("source state initializer `{}` {read} before its input is available; read earlier state, route inputs, or a resource in an activated component", plan.str(slot.name)));
        }
    }
    Ok(())
}
pub(crate) fn initial(plan: &Plan, id: u32, census: &mut crate::census::Census) -> String {
    let slot = &plan.slots[id as usize];
    let site = format!("slot:{id}");
    match state(plan, slot) {
        Err(why) => {
            census.refuse(site, why);
            "null".into()
        }
        Ok(()) if delayed(plan, slot) => "null".into(),
        Ok(()) => census.lower(plan, slot.init, &crate::expr::Scope::default(), &site),
    }
}
pub(crate) fn root_initializers(plan: &Plan, census: &mut crate::census::Census) -> String {
    let body = crate::resource::slots(plan)
        .iter()
        .enumerate()
        .filter_map(|(i, id)| {
            let slot = &plan.slots[*id as usize];
            (slot.owner.is_none() && delayed(plan, slot)).then(|| {
                let value = census.lower(
                    plan,
                    slot.init,
                    &crate::expr::Scope::default(),
                    &format!("slot:{id}"),
                );
                format!("s{i}={value};")
            })
        })
        .collect::<String>();
    if body.is_empty() {
        String::new()
    } else {
        format!("let initialized=false;function initialize(){{if(!initialized){{{body}initialized=true;}}}}")
    }
}

#[cfg(test)]
mod request_tests {
    include!("../tests/sources-carriers/mod.rs");
}

/// Outside a route's existing input mechanism, changing request arguments
/// still needs an input identity; immutable state is a constant argument here.
pub(crate) fn arguments(plan: &Plan, row: &exact_plan::ResourcesRow) -> Checked<String> {
    if !crate::routes::enabled(plan) && !keyed(plan) {
        let written = crate::active::writable(plan);
        for arg in row.args.iter() {
            if crate::active::access(plan, plan.arg(arg).expr, exact_plan::Opcode::LoadSlot)
                .iter()
                .any(|s| written.contains(s))
            {
                return Err("resource changing arguments need request input identity; use a constant argument or a routed resource".into());
            }
        }
    }
    row.args
        .iter()
        .map(|a| crate::expr::expr(plan, plan.arg(a).expr))
        .collect::<Checked<Vec<_>>>()
        .map(|v| v.join(","))
}

/// Admission is independent for each resource feature; the row type and a
/// constant placeholder already have the source table's representation.
pub(crate) fn resource(plan: &Plan, row: &exact_plan::ResourcesRow) -> Checked<String> {
    for (unsupported, why) in [
        (
            row.placeholder.is_some(),
            "resource placeholder source needs synchronous placeholder delivery; use a constant else empty value",
        ),
        (
            row.reader,
            "resource reader needs streaming delivery; use a one-shot source",
        ),
        (
            row.keep,
            "resource keep needs a session kept-answer store; remove keep",
        ),
        (
            row.initial.len != 0,
            "resource initial needs baked-answer argument identity; use a constant else empty value",
        ),
    ] {
        if unsupported {
            return Err(why.into());
        }
    }
    value(
        &exact_runner::runner::resource_placeholder(plan, row, &[], false)
            .ok_or("resource placeholder has no source value representation")?,
    )
}
fn value(v: &exact_plan::Value) -> Checked<String> {
    use exact_plan::Value::*;
    Ok(match v {
        Number(n) if n.is_finite() => serde_json::to_string(n).map_err(|e| e.to_string())?,
        Number(_) => return Err("resource placeholder needs finite numbers".into()),
        Bool(b) => b.to_string(),
        Unit => "undefined".into(),
        Option(None) => "null".into(),
        Option(Some(v)) => value(v)?,
        List(items) | Record(items) => format!(
            "[{}]",
            items
                .iter()
                .map(value)
                .collect::<Checked<Vec<_>>>()?
                .join(",")
        ),
        v => quote(
            v.as_str()
                .ok_or("resource placeholder has no source value representation")?,
        ),
    })
}

/// The established one-key emitter is a specialization: only plans with an
/// item family need the runtime membership table and argument identities.
pub(crate) fn keyed(plan: &Plan) -> bool {
    plan.resources.iter().any(|r| !r.each.is_empty())
}

pub(crate) fn keyed_row(plan: &Plan, row: &exact_plan::ResourcesRow) -> Checked<String> {
    let source = plan
        .fetches
        .iter()
        .position(|f| plan.str(plan.sources[f.source.0 as usize].name) == plan.str(row.source))
        .ok_or("resource needs a declared source")?;
    if plan.fetches[source].params.len != row.args.len {
        return Err("resource source argument count".into());
    }
    let mut member = row.clone();
    let entries = if let Some((list, key)) = plan.resource_each(row) {
        member.ty = plan
            .type_(row.ty)
            .elem
            .ok_or("resource each needs a list type")?;
        format!(
            "{}.map(p0=>[{},p0])",
            crate::expr::expr(plan, list)?,
            crate::expr::expr(plan, key)?
        )
    } else {
        "[[\"\",undefined]]".into()
    };
    member.each = Default::default();
    let initial = resource(plan, &member)?;
    let args = row
        .args
        .iter()
        .map(|a| crate::expr::expr(plan, plan.arg(a).expr))
        .collect::<Checked<Vec<_>>>()?
        .join(",");
    let gate = row
        .gate
        .iter()
        .next()
        .map(|a| crate::expr::expr(plan, plan.arg(a).expr))
        .transpose()?
        .unwrap_or("true".into());
    Ok(format!(
        "{{each:{},entries:()=>{entries},members:[],initial:()=>{initial},value:{},pending:false,failed:false,failure:null,gate:p0=>{gate},args:p0=>[{args}],request:args=>requestFor({source},args),decode:v=>{},source:{},origin:{}}}",
        !row.each.is_empty(),
        if row.each.is_empty() {
            initial.as_str()
        } else {
            "[]"
        },
        decode(
            plan,
            member.ty,
            &selected(plan, plan.fetches[source].pointer, "v")
        )?,
        quote(plan.str(row.source)),
        quote(plan.str(plan.fetches[source].origin))
    ))
}
