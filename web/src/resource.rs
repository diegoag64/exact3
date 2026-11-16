//! The asynchronous slice is held to Engine::deliver until LLP 1172.011 step 3a.
use crate::{active, census::Census, projection::Page};
use exact_kernel::{NodeType, PropId};
use exact_plan::{ArmsId, BindingKind, Code, NodesId, Opcode, Plan, RegionKind, Stdlib, TypeKind, TypesId};
use exact_runner::vm::instructions;
use Opcode::{Bool, Number, Return, Str};
type Checked<T> = Result<T, String>;
pub(crate) fn quote(s: &str) -> String {
    serde_json::to_string(s).unwrap().replace('<', "\\u003c")
}
pub(crate) fn live(plan: &Plan, snapshot: bool) -> bool {
    !snapshot
        && (crate::admission::clock::enabled(plan)
            || !plan.resources.is_empty()
            || !plan.mutations.is_empty()
            || crate::routes::enabled(plan))
}
// Only reachable arithmetic can make a finite input non-finite.
pub(crate) fn guarded(plan: &Plan, root: Option<Code>) -> bool {
    let codes: Vec<_> = plan
        .bindings
        .iter()
        .map(|b| b.expr)
        .chain(plan.regions.iter().flat_map(|r| [r.subject, r.key]))
        .chain(plan.handlers.iter().flat_map(|h| {
            std::iter::once(plan.action(h.action).body)
                .chain(h.args.iter().map(|a| plan.arg(a).expr))
        }))
        .chain(
            plan.mutations
                .iter()
                .filter_map(|m| m.then.map(|a| plan.action(a).body)),
        )
        .chain(
            plan.timers
                .iter()
                .flat_map(|t| [t.gate, t.key, plan.action(t.action).body]),
        )
        .chain(
            plan.resources
                .iter()
                .flat_map(|r| active::resource_inputs(plan, r)),
        )
        .collect();
    active::walk(plan, root.map_or(codes, |c| vec![c]))
        .iter()
        .any(|i| {
            matches!(
                i.op,
                Opcode::Add | Opcode::Sub | Opcode::Mul | Opcode::Div | Opcode::Rem
            )
        })
}
pub(crate) fn expr(plan: &Plan, code: Code) -> Checked<String> {
    let mut stack: Vec<String> = vec![];
    let mut statements = String::new();
    let mut locals: Vec<String> = vec![];
    let mut choices = vec![];
    let mut joins = std::collections::BTreeMap::new();
    let mut code = instructions(plan.code(code));
    let reached = slots(plan);
    // Whether the value last pushed is an option, so `some` of it would nest options.
    let mut optional = false;
    while let Some(instruction) = code.next() {
        let i = instruction.map_err(|e| format!("{e:?}"))?;
        if let Some((condition, yes)) = joins.remove(&i.pc) {
            let no = stack.pop().ok_or("conditional result")?;
            stack.push(format!("({condition}?{yes}:{no})"));
        }
        let id = i.args[0] as u32;
        let state = || reached.binary_search(&id).map_err(|_| "unreached state");
        let pop = |s: &mut Vec<String>| s.pop().ok_or("resource expression stack".to_string());
        let value = match i.op {
            Opcode::Str => quote(plan.str(exact_plan::StrId(id))),
            Opcode::Number if i.number.is_finite() => i.number.to_string(),
            Opcode::Bool => (id != 0).to_string(),
            Opcode::Unit => "undefined".into(),
            Opcode::BindLocal => {
                locals.push(pop(&mut stack)?);
                continue;
            }
            Opcode::DropLocal => {
                locals.pop().ok_or("resource local")?;
                continue;
            }
            Opcode::LoadLocal => locals.iter().rev().nth(id as usize).ok_or("resource local")?.clone(),
            Opcode::JumpIfFalse => {
                choices.push((pop(&mut stack)?, locals.clone(), stack.clone()));
                continue;
            }
            Opcode::JumpIfNone => {
                choices.push((
                    format!("({}!==null)", stack.last().ok_or("option match")?),
                    locals.clone(),
                    stack.clone(),
                ));
                continue;
            }
            Opcode::Unwrap => pop(&mut stack)?,
            Opcode::Pop => {
                pop(&mut stack)?;
                continue;
            }
            Opcode::Jump => {
                let (condition, saved, saved_stack) = choices.pop().ok_or("resource branch")?;
                joins.insert(id as usize, (condition, pop(&mut stack)?));
                locals = saved;
                stack = saved_stack;
                continue;
            }
            Opcode::LoadSlot if plan.router.is_some_and(|r| r.0 == id) => "nav".into(),
            Opcode::LoadSlot => format!("s{}", state()?),
            Opcode::LoadDerive => {
                let d = &plan.derives[id as usize];
                let value = expr(plan, d.body)?;
                if guarded(plan, None) {
                    format!("finite({value},{})", quote(plan.str(d.name)))
                } else {
                    value
                }
            }
            Opcode::None => "null".into(),
            Opcode::Some => {
                let value = pop(&mut stack)?;
                if optional { return Err("nested option needs a record around its inner option".into()); }
                value
            },
            Opcode::List if !plan.mutations.is_empty() => {
                let values = stack.split_off(stack.len().checked_sub(id as usize).ok_or("list items")?);
                format!("[{}]", values.join(","))
            }
            Opcode::Record => {
                let n = plan.type_(TypesId(id)).fields.len as usize;
                let values = stack.split_off(stack.len().checked_sub(n).ok_or("record fields")?);
                format!("[{}]", values.join(","))
            }
            Opcode::PendingMutation => format!("mutations[{id}].pending"),
            Opcode::FailedMutation => format!("(mutations[{id}].failure!==null)"),
            Opcode::FailureMutation => format!("mutations[{id}].failure"),
            Opcode::Send => {
                let args = stack.split_off(stack.len().checked_sub(i.args[2] as usize).ok_or("send arguments")?);
                let source = plan
                    .fetches
                    .iter()
                    .position(|f| {
                        plan.str(plan.sources[f.source.0 as usize].name)
                            == plan.str(exact_plan::StrId(i.args[1] as u32))
                    })
                    .ok_or("mutation needs a declared source")?;
                statements.push_str(&format!("send({id},{source},[{}]);", args.join(",")));
                continue;
            }
            Opcode::LoadResource => format!("resources[{id}].value"),
            Opcode::PendingResource => format!("resources[{id}].pending"),
            Opcode::FailedResource => format!("resources[{id}].failed"),
            Opcode::FailureResource => format!("resources[{id}].failure"),
            Opcode::LoadItem if crate::routes::joined(plan) => format!("items[{id}]"),
            Opcode::LoadItem if id == 0 => "v".into(),
            Opcode::LoadParam => format!("p{id}"),
            Opcode::LoadBound if id == 0 => {
                if !plan.mutations.is_empty() {
                    "v".into()
                } else {
                    let field = code.next().ok_or("failure field")?.map_err(|e| format!("{e:?}"))?;
                    if field.op != Opcode::Field || field.args[0] != 0 {
                        return Err("resource failure projection beyond code".into());
                    }
                    "v[0]".into()
                }
            }
            Opcode::Eq | Opcode::Ne | Opcode::Div | Opcode::Sub | Opcode::Mul | Opcode::Rem => {
                let b = pop(&mut stack)?;
                let op = match i.op {
                    Opcode::Eq => "===",
                    Opcode::Ne => "!==",
                    Opcode::Div => "/",
                    Opcode::Rem => "%",
                    Opcode::Sub => "-",
                    _ => "*",
                };
                let a = pop(&mut stack)?;
                if !plan.mutations.is_empty() && matches!(i.op, Opcode::Eq | Opcode::Ne) {
                    format!("({}equal({a},{b}))", if i.op == Opcode::Ne { "!" } else { "" })
                } else {
                    format!("({a}{op}{b})")
                }
            }
            Opcode::Field => format!("{}[{id}]", pop(&mut stack)?),
            Opcode::Neg => format!("(-{})", pop(&mut stack)?),
            Opcode::Not => format!("(!{})", pop(&mut stack)?),
            Opcode::Add | Opcode::Concat => {
                let b = pop(&mut stack)?;
                format!("({}+{b})", pop(&mut stack)?)
            }
            Opcode::Call => match Stdlib::from_wire(id as u8) {
                Some(Stdlib::ToString) => {
                    let value = pop(&mut stack)?;
                    if value == "v" || value.ends_with(".value") || value.ends_with(".failure") {
                        return Err("resource text needs a scalar projection".into());
                    }
                    format!("String({value})")
                }
                Some(Stdlib::Length) => {
                    let value = pop(&mut stack)?;
                    if !value.ends_with(".value") {
                        return Err("resource length needs a list projection".into());
                    }
                    format!("{value}.length")
                }
                Some(f) if crate::routes::enabled(plan) => crate::routes::call(plan, f, &mut stack)?,
                _ => return Err("resource standard function".into()),
            },
            Opcode::Refresh => {
                if !plan.mutations.is_empty() || !plan.timers.is_empty() {
                    statements.push_str(&format!("forced.add({id});"));
                    continue;
                }
                if !statements.is_empty() {
                    return Err("resource action has several effects".into());
                }
                statements.push_str(&if guarded(plan, None) {
                    format!("refresh({id},true);")
                } else {
                    format!("ask({id},true);")
                });
                continue;
            }
            Opcode::StoreSlot if plan.router.is_some_and(|r| r.0 == id) => {
                statements.push_str(&format!("nav={};", pop(&mut stack)?));continue;
            }
            Opcode::StoreSlot => {
                let value = pop(&mut stack)?;
                let value = if guarded(plan, None) {
                    format!(
                        "finite({value},{})",
                        quote(plan.str(plan.slots[id as usize].name))
                    )
                } else {
                    value
                };
                if plan.mutations.is_empty() && plan.timers.is_empty() {
                    if !statements.is_empty() {
                        return Err("resource action has several writes".into());
                    }
                    statements.push_str(&format!("s{}={value};", state()?));
                } else {
                    statements.push_str(&format!("write({},{value});", state()?));
                }
                continue;
            }
            Opcode::Return => continue,
            _ => return Err(format!("resource {:?} lowering", i.op)),
        };
        let ty = match i.op { Opcode::LoadSlot => plan.slots.get(id as usize).map(|s| s.ty), Opcode::LoadDerive => plan.derives.get(id as usize).map(|d| d.ty), _ => None };
        optional = matches!(i.op, Opcode::None | Opcode::Some) || ty.is_some_and(|t| plan.type_(t).kind == TypeKind::Option);
        stack.push(value);
    }
    if statements.is_empty() && stack.len() == 1 {
        Ok(stack.pop().unwrap())
    } else if !statements.is_empty() && stack.is_empty() {
        Ok(statements)
    } else {
        Err("resource expression result".into())
    }
}
pub(crate) fn decode(plan: &Plan, ty: TypesId, value: &str) -> Checked<String> {
    let row = plan.type_(ty);
    Ok(match row.kind {
        TypeKind::String => format!("scalar({value},'string')"),
        TypeKind::Number => format!("scalar({value},'number')"),
        TypeKind::List => format!(
            "array({value}).map(v=>{})",
            decode(plan, row.elem.ok_or("list element")?, "v")?
        ),
        TypeKind::Record => format!(
            "[{}]",
            row.fields
                .iter()
                .map(|id| {
                    let f = &plan.fields[id.0 as usize];
                    if plan.mutations.is_empty() && plan.timers.is_empty() {
                        decode(plan, f.ty, &format!("{value}[{}]", quote(plan.str(f.name))))
                    } else {
                        Ok(format!(
                            "field({value},{},v=>{})",
                            quote(plan.str(f.name)),
                            decode(plan, f.ty, "v")?
                        ))
                    }
                })
                .collect::<Checked<Vec<_>>>()?
                .join(",")
        ),
        _ => return Err("resource shape beyond lists and scalar records".into()),
    })
}
fn key_expr(plan: &Plan, code: Code) -> Checked<String> {
    let value = expr(plan, code)?;
    Ok(if guarded(plan, Some(code)) {
        format!("finite({value},'key')")
    } else {
        value
    })
}
pub(crate) fn children(
    plan: &Plan,
    parent: Option<NodesId>,
    arm: Option<ArmsId>,
    census: &mut Census,
) -> Checked<String> {
    let mut rows = vec![];
    // A covered entry is inert, as the scene reads it: its navigation key is not its outlet's.
    let key = |n: &exact_plan::NodesRow, id: PropId| n.bindings.iter().map(|b| plan.binding(b)).find(|b| b.kind == BindingKind::Prop && b.id == id as u16);
    let outlet = plan.nodes.iter().find(|n| key(n, PropId::NavigationBack).is_some()).and_then(|n| key(&n, PropId::NavigationKey)).map_or(Ok(String::new()), |b| expr(plan, b.expr))?;
    for (id, node) in plan
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.parent == parent && n.arm == arm)
    {
        let mut tokens = std::collections::BTreeMap::new();
        let pressable = node.node_type == NodeType::Pressable as u8;
        let tag = match node.node_type {
            n if n == NodeType::View as u8 || n == NodeType::Text as u8 => "div",
            n if n == NodeType::Control as u8 || pressable => "button",
            n if n == NodeType::TextInput as u8 => "input",
            _ => return Err("resource node projection".into()),
        };
        let heading=heading_tag(plan,&node)?;
        let semantic=node.bindings.iter().map(|id|plan.binding(id)).find(|b|b.kind==BindingKind::Prop && b.id==PropId::SemanticTag as u16).map(|b|expr(plan,b.expr)).transpose()?;
        let tag=heading.as_deref().unwrap_or_else(|| if semantic.as_deref()==Some("\"main\""){ "main" }else{tag});
        let (mut attrs, mut styles, mut text, mut press, mut inert) = (vec![], vec![], None, "null".to_string(), String::new());
        if pressable { attrs.push("type:\"button\"".into()); styles.push(quote(crate::projection::RESET)); }
        for id in node.bindings.iter() {
            let b = plan.binding(id);
            let value = expr(plan, b.expr)?;
            if b.kind == BindingKind::Style {
                if !crate::projection::STYLES
                    .iter()
                    .any(|(s, ..)| *s as u16 == b.id)
                {
                    return Err(format!("resource style {} projection", b.id));
                }
                let value = match crate::lowering::lower(plan, b.expr)?.value {
                    crate::lowering::Expr::Number(n) => exact_plan::Value::Number(n),
                    crate::lowering::Expr::Text(s) => exact_plan::Value::str(&s),
                    _ => return Err("resource style needs a constant number or string".into()),
                };
                let mut style = exact_kernel::StyleProps::default();
                let (result, names) = exact_kernel::style::theme::recorded(|| {
                    exact_runner::bridge::set_binding_style(&mut style, &b, &value, plan)
                });
                let id = result.map_err(|e| format!("{e:?}"))?;
                if !names.is_empty() {
                    tokens.insert(id.name(), value.text().to_string());
                }
                let css = crate::projection::styles::declaration(&style, id, plan)?;
                styles.push(quote(&css));
            } else if b.kind == BindingKind::Prop {
                match b.id {
                    n if n == PropId::NavigationKey as u16 && !outlet.is_empty() && !node.bindings.iter().any(|b| plan.binding(b).id == PropId::NavigationBack as u16) => inert = format!(",inert:{value}!=={outlet}"),
                    n if n == PropId::AccessibilityRole as u16 && pressable && value == "\"button\"" => {},
                    n if n == PropId::Disabled as u16 && ["true", "false"].contains(&value.as_str()) => if value == "true" { attrs.push("disabled:\"\"".into()) },
                    n if crate::routes::joined(plan) && [PropId::SemanticTag as u16,PropId::NavigationKey as u16,PropId::NavigationBack as u16].contains(&n) => {},
                    n if heading.is_some() && [PropId::AccessibilityRole as u16,PropId::AccessibilityHeadingLevel as u16,PropId::FontShorthand as u16].contains(&n) => {},
                    n if n == PropId::Text as u16 => text = Some(value),
                    n if n == PropId::Value as u16 => attrs.push(format!("value:{value}")),
                    n if n == PropId::AccessibilityLabel as u16 => attrs.push(format!("'aria-label':{value}")),
                    n if n == PropId::TestId as u16 => attrs.push(format!("'data-testid':{value}")),
                    n if n == PropId::Type as u16 => attrs.push(format!("type:{value}")),
                    n if n == PropId::AccessibilityRole as u16 => attrs.push(format!("role:{value}")),
                    _ => return Err(format!("resource property {} projection",b.id)),
                }
            } else {
                return Err("resource binding projection".into());
            }
            let key = format!("binding {}", id.0);
            if !census.drops(&key) {
                census.record(key, "script");
            }
        }
        if let Some(site) = census.sites.get_mut(id) {
            site["site"]["tokens"] = serde_json::json!(tokens.into_iter().collect::<Vec<_>>());
            attrs.push(format!("'data-site':{id}"));
            census.styles.insert(
                id,
                styles
                    .iter()
                    .map(|s| serde_json::from_str::<String>(s).unwrap())
                    .collect(),
            );
            attrs.push(format!("style:hostStyles[{id}]"));
        }
        if census.sites.is_empty() && !styles.is_empty() {
            attrs.push(format!("style:{}", styles.join("+")));
        }
        Census::one_handler(node.handlers.len)?;
        for id in node.handlers.iter() {
            let h = plan.handler(id);
            if h.event != exact_plan::EventKind::Press
                && (plan.mutations.is_empty() && plan.timers.is_empty()
                    || h.event != exact_plan::EventKind::Input)
            {
                return Err("resource handler beyond a press".into());
            }
            let mut body = expr(plan, plan.action(h.action).body)?;
            let args: Vec<_> = h.args.iter().collect();
            for (index, arg) in args.iter().enumerate().rev() {
                body = format!("((p{index})=>{{{body}}})({});", expr(plan, plan.arg(*arg).expr)?);
            }
            press = if plan.mutations.is_empty() && plan.timers.is_empty() {
                if guarded(plan, None) {
                    format!("e=>{{e.stopPropagation();turn(()=>{{{body}}})}}")
                } else {
                    format!("e=>{{e.stopPropagation();{}gates();render()}}", body)
                }
            } else {
                let body = if h.event == exact_plan::EventKind::Input {
                    format!("const p0=e.target.value;{body}")
                } else {
                    body
                };
                format!("e=>{{e.stopPropagation();turn(()=>{{{body}}})}}")
            };
            let key = format!("handler {}", id.0);
            if !census.drops(&key) {
                census.record(key, "script");
            }
        }
        let content = if let Some(t) = text {
            format!("text:{t}")
        } else {
            format!(
                "children:{}",
                children(plan, Some(NodesId(id as u32)), node.arm, census)?
            )
        };
        census.emitted_handlers += usize::from(press != "null");
        let interaction=if crate::routes::enabled(plan)&&plan.handlers.is_empty(){String::new()}else{format!(",press:{press}")};
        rows.push((
            node.order,
            format!(
                "{{tag:'{tag}',key:'n{id}'+k,attrs:{{{}}},{content}{interaction}{inert}}}",
                attrs.join(",")
            ),
        ));
    }
    for (id, region) in plan
        .regions
        .iter()
        .enumerate()
        .filter(|(_, r)| r.parent == parent && r.arm == arm)
    {
        let subject = expr(plan, region.subject)?;
        let arms = region
            .arms
            .iter()
            .map(|a| children(plan, None, Some(a), census))
            .collect::<Checked<Vec<_>>>()?;
        let value = match (region.kind, arms.as_slice()) {
            (RegionKind::When, [a]) if crate::routes::joined(plan) => format!("...({subject}?((items)=>{a})([undefined,...items]):[])"),
            (RegionKind::When, [a]) => format!("...({subject}?{a}:[])"),
            (RegionKind::When, [a,b]) if crate::routes::joined(plan) => format!("...({subject}?((items)=>{a})([undefined,...items]):((items)=>{b})([undefined,...items]))"),
            (RegionKind::When, [a,b]) => format!("...({subject}?{a}:{b})"),
            (RegionKind::Each, [a]) if crate::routes::joined(plan) => format!(
                "...each({subject},v=>((items)=>{})([v,...items]),(v,key)=>((items)=>{{const k='r{id}:'+key;return {a}}})([v,...items]))", key_expr(plan,region.key)?),
            (RegionKind::Each, [a]) => format!(
                "...each({subject},v=>{},(v,key)=>{{const k='r{id}:'+key;return {a}}})",
                key_expr(plan, region.key)?
            ),
            (RegionKind::Match, [a, b]) => format!("...((v)=>v===null?{b}:{a})({subject})"),
            _ => return Err("resource region beyond keyed each and option match".into()),
        };
        rows.push((region.order, value));
    }
    rows.sort_by_key(|r| r.0);
    let rows = rows.into_iter().map(|r| r.1).collect::<Vec<_>>().join(",");
    Ok(format!("[{rows}]"))
}
pub(crate) fn slots(plan: &Plan) -> Vec<u32> {
    let mut reached = active::writable(plan);
    reached.extend(plan.mutations.iter().map(|m| m.slot.0));
    let mut codes = plan.bindings.iter().map(|b| b.expr).collect::<Vec<_>>();
    codes.extend(plan.regions.iter().flat_map(|r| [r.subject, r.key]));
    for r in &plan.resources {
        codes.extend(active::resource_inputs(plan, r));
    }
    codes.extend(plan.handlers.iter().map(|h| plan.action(h.action).body));
    reached.extend(
        plan.timers
            .iter()
            .flat_map(|t| active::access(plan, plan.action(t.action).body, Opcode::StoreSlot)),
    );
    codes.extend(
        plan.timers
            .iter()
            .flat_map(|t| [t.gate, t.key, plan.action(t.action).body]),
    );
    for code in codes {
        reached.extend(active::access(plan, code, Opcode::LoadSlot));
    }
    reached.into_iter().filter(|id| plan.router != Some(exact_plan::SlotsId(*id))).collect()
}
pub(crate) fn script(plan: &Plan, page: &mut Page, census: &mut Census) -> Checked<()> {
    if crate::admission::clock::enabled(plan) {
        return crate::mutation::script(plan, page, census, census.development);
    }
    if crate::routes::enabled(plan) {
        return crate::routes::script(plan, page, census);
    }
    if !plan.mutations.is_empty() {
        return crate::mutation::script(plan, page, census, census.development);
    }
    if plan.router.is_some() || !plan.mutations.is_empty() {
        return Err("resource routes or mutations".into());
    }
    let mut js = "<script>(()=>{const r=document.currentScript.parentElement;".to_string();
    for (id, index) in slots(plan).iter().enumerate() {
        let slot = &plan.slots[*index as usize];
        if slot.persist
            || !instructions(plan.code(slot.init))
                .all(|i| i.is_ok_and(|i| matches!(i.op, Bool | Number | Str | Return)))
        {
            return Err("resource state needs a nonpersisted scalar literal".into());
        }
        js.push_str(&format!("let s{id}={};", expr(plan, slot.init)?));
    }
    js.push_str("function scalar(v,t){if(typeof v!==t||(t==='number'&&!Number.isFinite(v)))throw Error('shape');return v}function array(v){if(!Array.isArray(v))throw Error('shape');return v}const resources=[");
    for (id, r) in plan.resources.iter().enumerate() {
        if !r.each.is_empty()
            || r.placeholder.is_some()
            || r.reader
            || r.keep
            || r.initial.len != 0
            || (r.placeholder_value.len != 0
                && !matches!(exact_plan::Value::from_bytes(plan.bytes(r.placeholder_value)), Ok(exact_plan::Value::List(items)) if items.is_empty()))
            || plan.type_(r.ty).kind != TypeKind::List
        {
            return Err("resource beyond an unseeded list with empty placeholder".into());
        }
        let fetch = plan
            .fetches
            .iter()
            .find(|f| plan.str(plan.sources[f.source.0 as usize].name) == plan.str(r.source))
            .ok_or("resource needs a declared source")?;
        if !fetch.headers.is_empty() || !plan.str(fetch.body).is_empty() || !plan.str(fetch.pointer).is_empty() {
            return Err("resource declared headers, body or pointer".into());
        }
        let mut url = plan.str(fetch.url).to_string();
        if fetch.params.len != r.args.len {
            return Err("resource source argument count".into());
        }
        for (part, arg) in fetch.params.iter().zip(r.args.iter()) {
            let arg = crate::lowering::lower(plan, plan.arg(arg).expr)?;
            let crate::lowering::Expr::Text(value) = arg.value else {
                return Err("resource request needs constant string arguments".into());
            };
            let encoded = value.bytes().fold(String::new(), |mut out, b| {
                use std::fmt::Write;
                if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                    out.push(b as char);
                } else {
                    write!(out, "%{b:02X}").unwrap();
                }
                out
            });
            url = url.replace(
                &format!("{{{}}}", plan.str(plan.fetch_parts[part.0 as usize].name)),
                &encoded,
            );
        }
        let gate = r
            .gate
            .iter()
            .map(|a| expr(plan, plan.arg(a).expr))
            .collect::<Checked<Vec<_>>>()?;
        // An absent gate state is unevaluated; false is the engine's sleeping state.
        js.push_str(&format!("{{value:[],pending:false,failed:false,failure:null,gate:()=>{},decode:v=>{},request:()=>({{method:{},url:{},body:'',headers:[]}})}},",gate.first().map(String::as_str).unwrap_or("true"),decode(plan,r.ty,"v")?,quote(plan.str(fetch.method)),quote(&url)));
        let key = format!("resource {id}");
        if !census.drops(&key) {
            census.record(key, "script");
        }
    }
    let guarded = guarded(plan, None);
    js.push_str(if guarded {
        "];const k='';const view=()=>"
    } else {
        "];const k='';function render(){patch(r,"
    });
    js.push_str(&children(plan, None, None, census)?);
    js.push_str(if guarded { ";" } else { ")} " });
    let mut runtime = include_str!("resource.js").to_owned();
    if guarded {
        let values = (0..slots(plan).len())
            .map(|i| format!("s{i}"))
            .collect::<Vec<_>>()
            .join(",");
        js.push_str(&format!(
            "const read=()=>[{values}],restore=v=>{{[{values}]=v}};"
        ));
        js.push_str(include_str!("finite.js"));
        js.push_str(include_str!("resource-turn.js"));
        runtime = runtime.replace("entry.status='Consumed';resource.pending=false;", "entry.status='Consumed';const result=turn(()=>{resource.pending=false;")
            .replace("if(!kind)resource.value=value;gates();render();return 'Accepted';", "if(!kind)resource.value=value;});if(result==='CommitRefused')turn(()=>{resource.pending=false;resource.failed=true;resource.failure=['error',turn.error.message,''];});return 'Accepted';")
            .replace("if(resource.enabled)ask(index,before[index]===false);else cancel(resource);", "effects.push(()=>{if(resource.enabled)ask(index,before[index]===false);else cancel(resource);});")
            .replace("gates();render();", "turn(()=>{});");
        if census.development {
            runtime = runtime.replace("r.exact={", "r.exact={get verdict(){return verdict},");
        }
    }
    let runtime = runtime.as_str();
    if plan
        .nodes
        .iter()
        .any(|n| !n.handlers.is_empty() && crate::admission::repeated(plan, n.parent, n.arm))
    {
        js.push_str(&runtime.replace(
            "node.onclick=row.press||null;",
            "node._press=row.press;node._door=e=>r.contains(node)?(node._press(e),'Accepted'):'Dropped';node.onclick=row.press?node._door:null;",
        ));
    } else {
        js.push_str(runtime);
    }
    js.push_str("})();</script>");
    census.handler_count(plan, census.emitted_handlers)?;
    page.html.push_str(&js);
    Ok(())
}

fn heading_tag(plan:&Plan,node:&exact_plan::NodesRow)->Checked<Option<String>>{
    let mut props=exact_kernel::PropList::default();
    for id in node.bindings.iter(){let b=plan.binding(id);
        if b.kind!=BindingKind::Prop||![PropId::AccessibilityRole as u16,PropId::AccessibilityHeadingLevel as u16].contains(&b.id){continue;}
        let value=match crate::lowering::lower(plan,b.expr)?.value {
            crate::lowering::Expr::Number(n)=>exact_plan::Value::Number(n),
            crate::lowering::Expr::Text(s)=>exact_plan::Value::str(&s),
            _=>return Err("Role and heading metadata need constant numbers or text".into()),
        };
        let (id,value)=exact_runner::bridge::prop_value(b.id,&value).map_err(|e|format!("{e:?}"))?;
        props.set(id,value);
    }
    crate::projection::heading_tag(&props)
}
