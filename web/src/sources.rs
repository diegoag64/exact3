//! Source row kinds and their wire forms. Expressions already lower lists and
//! records; decoding adds JSON shape validation and declared-field projection.
use super::{quote, transactional, Checked};
use exact_plan::{Plan, TypeKind, TypesId};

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
    plan.resources.iter().any(|r| {
        rich(plan, r.ty)
            || (transactional(plan)
                && !crate::routes::enabled(plan)
                && plan.type_(r.ty).kind == TypeKind::Record)
    }) || plan.mutations.iter().any(|m| rich(plan, m.ty))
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
const HELPERS:&str = "function $kind(v){return v===null?'null':Array.isArray(v)?'an array':({boolean:'a bool',number:'a number',string:'a string',object:'an object'})[typeof v]}function $scalar(v,t){if(typeof v!==t)throw Error('expected '+({boolean:'a bool',number:'a number',string:'a string'})[t]+', got '+$kind(v));if(t==='number'&&!Number.isFinite(v))throw Error('a number out of range');return v}function $array(v){if(!Array.isArray(v))throw Error('expected an array, got '+$kind(v));return v}function $record(v,fields){if(!v||typeof v!=='object'||Array.isArray(v))throw Error('expected an object, got '+$kind(v));return fields.map(([n,f,o])=>{if(!Object.hasOwn(v,n)){if(o)return null;throw Error('field `'+n+'` is missing')}try{return f(v[n])}catch(e){throw Error('field `'+n+'`: '+e.message)}})}function $pointer(v,p){for(const t of p.slice(1).split('/')){const k=t.replaceAll('~1','/').replaceAll('~0','~');if(v===null||typeof v!=='object'||!Object.hasOwn(v,k)||(Array.isArray(v)&&! /^(0|[1-9][0-9]*)$/.test(k)))throw Error('the reply has nothing at `'+p+'`');v=v[k]}return v}";

pub(crate) fn helpers(plan: &Plan) -> &'static str {
    if plan.fetches.iter().any(|f| !plan.str(f.pointer).is_empty()) {
        HELPERS
    } else {
        HELPERS.split_once("function $pointer").unwrap().0
    }
}

/// Hooks must still name the runtime they extend; a missing hook refuses the build.
pub(crate) fn wire(plan: &Plan, mut runtime: String) -> Checked<String> {
    if !extended(plan) {
        return Ok(runtime);
    }
    for (from, to) in [
        (
            "release();scan(true);verdict='Accepted';",
            "scan(true);schedule();release();verdict='Accepted';",
        ),
        (
            "forced.clear();scan(false);verdict=",
            "forced.clear();verdict=",
        ),
        ("}schedule();return verdict;", "}return verdict;"),
        (
            "turn(apply({failure:['error',turn.error.message,'']}))",
            "failedTurn(entry,turn.error)",
        ),
    ] {
        if !runtime.contains(from) {
            return Err(format!("source runtime hook absent: {from}"));
        }
        runtime = runtime.replace(from, to);
    }
    let start = runtime
        .find("function scalar(")
        .ok_or("source scalar validator hook absent")?;
    let end = runtime
        .find("function snapshot(")
        .ok_or("source snapshot hook absent")?;
    runtime.replace_range(start..end, "");
    // A transport handles transport errors. A delivery defect is never recast as a network reply.
    let from=".then(async response=>complete(capability,{status:response.status,body:await response.text()})).catch(error=>complete(capability,{kind:error.name==='AbortError'?'Refused':error.name==='TimeoutError'?'Timeout':'Network',message:error.message}));";
    let to=".then(async response=>({status:response.status,body:await response.text()})).catch(error=>({kind:error.name==='AbortError'?'Refused':error.name==='TimeoutError'?'Timeout':'Network',message:error.message})).then(reply=>complete(capability,reply));";
    if !runtime.contains(from) {
        return Err("source transport delivery hook absent".into());
    }
    runtime = runtime.replace(from, to);
    runtime.push_str("function failedTurn(entry,error){const row=entry.mutation===undefined?resources[entry.resource]:mutations[entry.mutation];if(entry.mutation===undefined){row.active=null;row.failed=true}else row.active=row.active.filter(e=>e!==entry);row.pending=!!row.active?.length;row.failure=['error',error.message,''];try{prepared=view();commitView()}catch(cause){console.error(cause)}return verdict='CommitRefused'}");
    if plan.fetches.iter().any(|f| !plan.str(f.pointer).is_empty()) {
        let pointers = plan
            .fetches
            .iter()
            .map(|f| quote(plan.str(f.pointer)))
            .collect::<Vec<_>>()
            .join(",");
        runtime = format!("const sourcePointers=[{pointers}];{runtime}");
        let from = "row.decode(parsed)";
        if !runtime.contains(from) {
            return Err("source pointer reply hook absent".into());
        }
        runtime=runtime.replace(from,"row.decode(entry.mutation===undefined||!sourcePointers[entry.source]?parsed:$pointer(parsed,sourcePointers[entry.source]))");
    }
    Ok(runtime)
}

#[cfg(test)]
mod tests {
    #[test]
    fn seeded_source_runtime_hooks_refuse_missing_text() {
        let plan =
            contract::compile(include_str!("../../apps/web-fixture/sources/app.contract")).unwrap();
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
