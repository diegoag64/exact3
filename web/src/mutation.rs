//! Transactional mutation lowering, compared with the runner (LLP 1172.011 E10).
use crate::{
    census::Census,
    projection::Page,
    resource::{children, decode, expr, quote, slots},
};
use exact_plan::{Opcode, Plan, TypeKind};
use exact_runner::vm::instructions;
type Checked<T> = Result<T, String>;
pub(crate) fn script(plan: &Plan, page: &mut Page, census: &mut Census, development: bool) -> Checked<()> {
    if plan.router.is_some() && !crate::routes::stateful(plan) {
        return Err("mutation routes".into());
    }
    if plan.derives.iter().any(|d| {
        instructions(plan.code(d.body)).any(|i| {
            i.is_ok_and(|i| {
                matches!(
                    i.op,
                    Opcode::PendingMutation | Opcode::FailedMutation | Opcode::FailureMutation
                )
            })
        })
    }) {
        return Err(
            "mutation status derives are not generated; read mutation status directly in the view or gate".into(),
        );
    }
    for action in &plan.actions {
        let ops = instructions(plan.code(action.body))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("{e:?}"))?;
        if ops.iter().any(|i| i.op == Opcode::Send)
            && ops
                .iter()
                .any(|i| i.op == Opcode::StoreSlot && plan.mutations.iter().any(|m| m.slot.0 == i.args[0] as u32))
        {
            return Err(
                "mutation actions cannot mix sends and mutation assignments; put the assignment in a separate action"
                    .into(),
            );
        }
    }
    let reached = slots(plan);
    let emitted_start = census.emitted_handlers;
    let mut js = "<script>(()=>{const r=document.currentScript.parentElement;".to_owned();
    let routed = plan.router.is_some();
    if routed {
        js.push_str(&crate::routes::prelude(plan));
        js.push_str(include_str!("route-session.js"));
    }
    for (i, id) in reached.iter().enumerate() {
        let slot = &plan.slots[*id as usize];
        if slot.persist
            || !instructions(plan.code(slot.init)).all(|i| {
                i.is_ok_and(|i| {
                    matches!(
                        i.op,
                        Opcode::Bool | Opcode::Number | Opcode::Str | Opcode::None | Opcode::Return
                    )
                })
            })
        {
            return Err("mutation state needs a nonpersisted scalar or empty option literal".into());
        }
        js.push_str(&format!("let s{i}={};", expr(plan, slot.init)?));
    }
    let values = (0..reached.len())
        .map(|i| format!("s{i}"))
        .collect::<Vec<_>>()
        .join(",");
    js.push_str(&format!(
        "const read=()=>[{values}],restore=v=>{{[{values}]=v}},writes=[{}];",
        reached
            .iter()
            .map(|id| plan
                .mutations
                .iter()
                .position(|m| m.slot.0 == *id)
                .map_or("-1".into(), |i| i.to_string()))
            .collect::<Vec<_>>()
            .join(",")
    ));
    if crate::resource::sources::extended(plan) {
        js.push_str(crate::resource::sources::helpers(plan));
    }
    js.push_str("function applyWrite(i,v){const a=read();a[i]=v;restore(a);if(writes[i]>=0){const m=mutations[writes[i]];m.failure=null;if(m.mode==='newest'){if(m.active.length)ended.add(writes[i]);m.active=[];}}}const sources=[");
    for f in &plan.fetches {
        if !f.headers.is_empty()
            || (!plan.str(f.body).is_empty() && plan.str(f.body) != "json")
        {
            return Err("mutation source needs plain JSON without headers".into());
        }
        let params = plan.fetch_parts(f.params).map(|(name, _)| name).collect::<Vec<_>>();
        let signature = &plan.sources[f.source.0 as usize];
        if signature.params.iter().any(|p| {
            !matches!(
                plan.type_(plan.source_params[p.0 as usize].ty).kind,
                TypeKind::String | TypeKind::Number | TypeKind::Bool
            )
        }) {
            return Err(
                "mutation source arguments need scalar types; flatten the record into scalar parameters".into(),
            );
        }
        if plan.str(f.body) == "json" && params.windows(2).any(|w| w[0] > w[1]) {
            return Err(
                "mutation JSON parameters need lexical declaration order; reorder the source parameters and its calls"
                    .into(),
            );
        }
        let body = if plan.str(f.body).is_empty() {
            "''".into()
        } else {
            format!(
                "JSON.stringify({{{}}})",
                params
                    .iter()
                    .enumerate()
                    .map(|(i, name)| format!("{}:args[{i}]", quote(name)))
                    .collect::<Vec<_>>()
                    .join(",")
            )
        };
        js.push_str(&format!(
            "args=>({{method:{},url:{},body:{body},headers:{}}}),",
            quote(plan.str(f.method)),
            params
                .iter()
                .enumerate()
                .fold(quote(plan.str(f.url)), |url, (i, name)| format!(
                    "{url}.replaceAll({},encode(args[{i}]))",
                    quote(&format!("{{{name}}}"))
                )),
            if plan.str(f.body).is_empty() {
                "[['Accept','application/json']]"
            } else {
                "[['Accept','application/json'],['Content-Type','application/json']]"
            }
        ));
    }
    js.push_str("],resources=[");
    for (i, row) in plan.resources.iter().enumerate() {
        if !row.each.is_empty()
            || row.keep
            || row.reader
            || row.placeholder.is_some()
            || row.initial.len != 0
            || (!routed
                && plan.type_(row.ty).kind != TypeKind::Record
                && row.placeholder_value.len != 0
                && !matches!(exact_plan::Value::from_bytes(plan.bytes(row.placeholder_value)),Ok(exact_plan::Value::List(items)) if items.is_empty()))
            || (!routed && !matches!(plan.type_(row.ty).kind, TypeKind::List | TypeKind::Record))
        {
            return Err("mutation refresh needs an unseeded list or record resource".into());
        }
        let source = plan
            .fetches
            .iter()
            .position(|f| plan.str(plan.sources[f.source.0 as usize].name) == plan.str(row.source))
            .ok_or("mutation refresh needs a declared source")?;
        let args = row
            .args
            .iter()
            .map(|a| if routed {expr(plan, plan.arg(a).expr)} else {match crate::lowering::lower(plan, plan.arg(a).expr)?.value {
                crate::lowering::Expr::Text(text) => Ok(quote(&text)),
                _ => Err("mutation refresh needs constant string source arguments".into()),
            }})
            .collect::<Checked<Vec<_>>>()?
            .join(",");
        let gates = row
            .gate
            .iter()
            .map(|a| expr(plan, plan.arg(a).expr))
            .collect::<Checked<Vec<_>>>()?;
        js.push_str(&format!("{{value:{},pending:false,failed:false,failure:null,active:null,gate:()=>{},request:()=>requestFor({source},[{args}]),decode:v=>{},source:{},origin:{}}},",if routed { placeholder(plan,row.placeholder_value)? } else if plan.type_(row.ty).kind == TypeKind::Record { value(&exact_runner::runner::resource_placeholder(plan,row,&[],false).ok_or("record resource needs a placeholder")?)? } else { "[]".into() },gates.first().map_or("true",String::as_str),decode(plan,row.ty,&crate::resource::sources::selected(plan,plan.fetches[source].pointer,"v"))?,quote(plan.str(row.source)),quote(plan.str(plan.fetches[source].origin))));
        let key = format!("resource {i}");
        if !census.drops(&key) {
            census.record(key, "script");
        }
    }
    js.push_str("],mutations=[");
    for row in &plan.mutations {
        let slot = reached.binary_search(&row.slot.0).map_err(|_| "mutation slot")?;
        let refresh =
            &plan.mutation_refreshes[row.refreshes.start as usize..(row.refreshes.start + row.refreshes.len) as usize];
        js.push_str(&format!("{{get value(){{return s{slot}}},set value(v){{s{slot}=v}},mode:{},pending:false,failure:null,active:[],waiting:[],then:{},due:Infinity,next:Infinity,stalled:null,concluded:0,refresh:[{}],decode:v=>{}}},",quote(match row.mode {exact_plan::MutationMode::Newest=>"newest",exact_plan::MutationMode::Queue=>"queue",_=>"parallel"}),row.then.map(|id|expr(plan,plan.action(id).body).map(|b|format!("()=>{{{b}}}"))).transpose()?.unwrap_or("null".into()),refresh.iter().map(|r|r.resource.0.to_string()).collect::<Vec<_>>().join(","),decode(plan,row.ty,"v")?));
    }
    if crate::routes::joined(plan) { js.push_str("];const k='';const items=[];const view=()=>"); } else { js.push_str("];const k='';const view=()=>"); }
    js.push_str(&children(plan, None, None, census)?);
    js.push(';');
    js.push_str(&format!(
        "const sourceNames=[{}],origins=[{}];",
        plan.fetches
            .iter()
            .map(|f| quote(plan.str(plan.sources[f.source.0 as usize].name)))
            .collect::<Vec<_>>()
            .join(","),
        plan.fetches
            .iter()
            .map(|f| quote(plan.str(f.origin)))
            .collect::<Vec<_>>()
            .join(",")
    ));
    let runtime = include_str!("mutation.js").replace(
        "/*finite*/",
        if crate::resource::guarded(plan, None) {
            include_str!("finite.js")
        } else {
            ""
        },
    );
    let runtime = if development {
        runtime.to_owned()
    } else {
        runtime.replace(",capabilities=[],work=[],cancelled=[],deliveries=[]", "")
            .replace("capabilities.push(capability);", "")
            .replace("cancelled.push(entry.capability.ticket);", "")
            .replace("work.push({ticket,forced,method:request.method,url:request.url,body:request.body,headers:request.headers});", "")
            .replace("deliveries.push({ticket:capability.ticket,kind:reply.kind||'Response',verdict:result});", "")
            .replace("function complete(capability,reply){const result=deliver(capability,reply);return result;}", "const complete=deliver;")
            .replace("defer=false,", "").replace("defer?'Accepted':", "").replace("hidden||defer||pumping", "hidden||pumping")
    };
    let numeric = plan.fetches.iter().any(|f| {
        plan.sources[f.source.0 as usize]
            .params
            .iter()
            .any(|p| plan.type_(plan.source_params[p.0 as usize].ty).kind == TypeKind::Number)
    });
    let runtime = if crate::resource::guarded(plan, None) && numeric {
        runtime
    } else {
        runtime.replace("args.forEach(finite);", "")
    };
    let runtime = if routed {
        runtime
            .replace("sync();gates();", "sync();routeGates();")
            .replace(
                "return {slots:read(),",
                "return {navigation:nav,slots:read(),",
            )
            .replace(
                "restore(saved.slots);",
                "restore(saved.slots);nav=saved.navigation;",
            )
            .replace(
                "function commitView(){patch(r,prepared);}",
                "function commitView(){patch(r,prepared);routeCommit();}",
            )
    } else {
        runtime
    };
    let runtime = crate::admission::clock::wire(plan, runtime)?;
    let runtime = crate::resource::sources::wire(plan, runtime)?;
    js.push_str(&runtime);
    let each = include_str!("resource.js")
        .split_once("function each(")
        .unwrap()
        .1
        .split_once("function patch(")
        .unwrap()
        .0;
    js.push_str("function each(");
    js.push_str(each);
    js.push_str(
        &crate::active::events::wire(
            plan,
            include_str!("mutation-dom.js"),
            "if(row.tag!=='input')node.onclick=row.press?node._door:null;",
        )?
        .replace(
            "node._press=row.press;",
            if crate::routes::joined(plan) {
                "node._press=row.press;node.inert=!!row.inert;"
            } else {
                "node._press=row.press;"
            },
        ),
    );
    if development {
        js.push_str(include_str!("mutation-dev.js"));
    }
    if routed && development { js.push_str(include_str!("route-dev.js")); }
    if crate::routes::joined(plan) && development {
        let detail = plan
            .resources
            .iter()
            .position(|r| plan.type_(r.ty).kind == TypeKind::Record)
            .unwrap();
        js.push_str(&format!("const routeFrame=r.routeCheck.frame;r.routeCheck.frame=()=>({{...routeFrame(),detail:resources[{detail}].value}});"));
        let targets = serde_json::json!([
            plan.resources
                .iter()
                .map(|r| plan.str(r.name))
                .collect::<Vec<_>>(),
            plan.mutations
                .iter()
                .map(|m| plan.str(m.name))
                .collect::<Vec<_>>()
        ]);
        js.push_str(&format!(
            "const hostTargets={targets},hostSites={};",
            serde_json::to_string(&census.sites)
                .unwrap()
                .replace('<', "\\u003c")
        ));
        js.push_str(&format!(
            "let hostStyles={};const hostProperties={};",
            serde_json::to_string(&census.styles)
                .unwrap()
                .replace('<', "\\u003c"),
            serde_json::json!(crate::projection::STYLES
                .iter()
                .map(|(id, css, _)| (id.name(), *css))
                .collect::<std::collections::BTreeMap<_, _>>())
        ));
        js.push_str(include_str!("host-dev.js"));
        js.push_str("adopt(r,view());if(!globalThis.exactSessionCold)turn(()=>{});})();</script>");
    } else {
        js.push_str("adopt(r,view());turn(()=>{});})();</script>");
    }
    census.handler_count(plan, census.emitted_handlers - emitted_start)?;
    page.html.push_str(&js);
    Ok(())
}

/// The resource's declared placeholder, as the page holds it until the reply.
fn placeholder(plan: &Plan, bytes: exact_plan::Bytes) -> Checked<String> {
    value(
        &exact_plan::Value::from_bytes(plan.bytes(bytes))
            .map_err(|_| "route resource needs a declared placeholder")?,
    )
}
fn value(v: &exact_plan::Value) -> Checked<String> {
    use exact_plan::Value::*;
    Ok(match v {
        Number(n) => serde_json::to_string(n).map_err(|e| e.to_string())?,
        Bool(b) => b.to_string(),
        Option(None) => "null".into(),
        List(items) | Record(items) => format!(
            "[{}]",
            items
                .iter()
                .map(value)
                .collect::<Checked<Vec<_>>>()?
                .join(",")
        ),
        v => quote(v.as_str().ok_or("route placeholder needs scalar records")?),
    })
}
