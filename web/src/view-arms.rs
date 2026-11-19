//! Route, conditional and keyed arms share the lexical layout used by the view.
use crate::{
    census::Census,
    expr::Scope,
    plan::Plan,
    resource::{key_expr, sources},
    shapes::{capture, environment},
};
use exact_plan::{Code, RegionKind};

#[allow(clippy::too_many_arguments, reason = "Grouping adds a one-use type.")]
pub(super) fn emit(
    plan: &Plan,
    census: &mut Census,
    scope: &Scope,
    id: usize,
    kind: RegionKind,
    subject: &str,
    key: Code,
    item: &str,
    index: Option<&str>,
    arms: &[(String, Scope)],
) -> Result<String, String> {
    let joined = crate::routes::joined(plan);
    let env = environment(plan, scope);
    let params: String = env.iter().map(|name| format!(",{name}")).collect();
    let frame = |value: &str, row_index: &str| {
        if joined {
            let indices = index.map_or_else(String::new, |_| format!(",[{row_index},...indices]"));
            format!(",[{value},...items]{indices}")
        } else {
            params.clone()
        }
    };
    let mut render = |expr: &str, arm: &Scope| {
        let names = environment(plan, arm);
        let mut params = vec!["k".to_owned()];
        params.extend(names);
        census
            .view_functions
            .declare(&params.join(","), &format!("return {expr}"))
    };
    let got = match (kind, arms) {
        (RegionKind::When, [(yes, yes_scope)]) => {
            let yes = render(yes, yes_scope);
            format!("({subject}?{yes}(k{}):[])", frame("undefined", "undefined"))
        }
        (RegionKind::When, [(yes, yes_scope), (no, no_scope)]) => {
            let yes = render(yes, yes_scope);
            let no = render(no, no_scope);
            let args = frame("undefined", "undefined");
            format!("({subject}?{yes}(k{args}):{no}(k{args}))")
        }
        (RegionKind::Match, [(some, some_scope), (none, none_scope)]) => {
            let some = render(some, some_scope);
            let none = render(none, none_scope);
            let some_args = if joined {
                frame(item, "undefined")
            } else {
                format!("{params},{item}")
            };
            let none_args = frame("undefined", "undefined");
            let select = census.view_functions.declare(
                &format!("k{params},{item}"),
                &format!("return {item}===null?{none}(k{none_args}):{some}(k{some_args})"),
            );
            format!("{select}(k{params},{subject})")
        }
        (RegionKind::Each, [(arm, _)]) => {
            let item_scope = scope.with(Some(item.into()), index.map(str::to_owned), false);
            let parent = capture(plan, scope);
            let pattern = index.map_or_else(|| item.into(), |i| format!("[{item},{i}]"));
            let layout = match (joined, env.as_slice()) {
                (true, [_, _]) => ",[a,b]".into(),
                (true, _) => ",a".into(),
                (false, []) => String::new(),
                (false, [one]) => format!(",{one}"),
                (false, many) => format!(",[{}]", many.join(",")),
            };
            let frames = if joined {
                let indices = index.map_or_else(String::new, |i| format!(",indices=[{i},...b]"));
                format!("const items=[{item},...a]{indices};")
            } else {
                String::new()
            };
            let key_expr = key_expr(plan, key, &item_scope)?;
            let key = census.view_functions.declare(
                &format!("{pattern},[k{layout}]"),
                &format!("{frames}return {key_expr}"),
            );
            let qualified = if joined && index.is_none() {
                scope.instances
            } else {
                crate::bindings::scoped(plan)
                    || plan
                        .slots
                        .iter()
                        .any(|s| s.owner.is_some() && (joined || sources::delayed(plan, s)))
            };
            let instance = if qualified {
                format!("JSON.stringify([...JSON.parse(parentKey||'[]'),[{id},key]])")
            } else {
                format!("'r{id}:'+key")
            };
            let row = census.view_functions.declare(
                &format!("{pattern},key,[parentKey{layout}]"),
                &format!("const k={instance};{frames}return {arm}"),
            );
            format!("each({subject},{key},{row},[k{parent}])")
        }
        _ => return Err("resource region beyond keyed each and option match".into()),
    };
    Ok(format!("...{got}"))
}
