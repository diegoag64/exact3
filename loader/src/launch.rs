//! A launch row resolved at a launch URL (LLP 1162.000 D3): the request `Open` makes there,
//! or nothing. The URL is matched as `open` matches it (`exact_location::canonical`, then the
//! router's launch, which opens `/` for a location it refuses), and the template is filled as
//! the runner fills a declared request's. Every function is `#[inline]`, so a product that
//! resolves no row compiles none of it.
use crate::Request;
use exact_plan::launch_set::{Launch, LaunchRow};
use exact_plan::{Plan, Value};
use exact_route::{Route, Router, Table};

/// The request `row` makes when `plan` opens `url`, or `None` when `Open` there would not.
#[inline]
pub fn resolve(plan: &Plan, row: &LaunchRow, url: &str) -> Option<Request> {
    let (name, params) = top(plan, url)?;
    let value = |t| eval(t, &name, &params);
    if value(&row.gate)? != Value::Bool(true) {
        return None;
    }
    let (mut out, mut rest) = (String::new(), row.url.as_str());
    while let Some(open) = rest.find('{') {
        let close = open + rest[open..].find('}')?;
        let (_, arg) = row.args.iter().find(|(n, _)| *n == rest[open + 1..close])?;
        out.push_str(&rest[..open]);
        let mut text = String::new();
        match value(arg)? {
            Value::Number(n) => exact_num::push_js(n, &mut text),
            Value::Bool(b) => text.push_str(if b { "true" } else { "false" }),
            v => text.push_str(v.as_str()?),
        }
        // RFC 6570 simple expansion: every byte but the unreserved, as `%XX`.
        for b in text.bytes() {
            match b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                true => out.push(char::from(b)),
                false => out.push_str(&format!("%{b:02X}")),
            }
        }
        rest = &rest[close + 1..];
    }
    out.push_str(rest);
    let (target, method, headers) = (
        row.resource.clone(),
        row.method.clone(),
        row.headers.clone(),
    );
    let (body, forced) = (Vec::new(), false);
    Some(Request {
        capability: (),
        target,
        method,
        url: out,
        headers,
        body,
        forced,
    })
}

/// The top route entry's name and parameter record when `plan` opens `url`.
#[inline]
fn top(plan: &Plan, url: &str) -> Option<(String, Vec<String>)> {
    if plan.router.is_none() {
        return (url == "/").then(|| (String::new(), Vec::new()));
    }
    let declared: Vec<_> = (plan.routes.iter())
        .map(|r| exact_location::Declared {
            name: plan.str(r.name),
            pattern: plan.str(r.pattern),
            parent: r.parent.map(|p| p.0 as usize),
            notfound: r.notfound,
        })
        .collect();
    let routes = declared.iter().zip(&plan.routes).map(|(d, r)| Route {
        name: d.name.into(),
        pattern: d.pattern.into(),
        parent: d.parent,
        tab: r.tab,
        notfound: d.notfound,
    });
    let table = Table {
        routes: routes.collect(),
    };
    let names = table.param_names();
    let queries: Vec<_> = plan.query_params.iter().map(|q| plan.str(q.name)).collect();
    let location = exact_location::canonical(&declared, &names, &queries, Some(url)).ok()?;
    let router = match Router::launch(&table, &location) {
        (router, None) => router,
        (_, Some(_)) => Router::launch(&table, "/").0,
    };
    let entry = exact_route::top(&router)?;
    let params = names
        .iter()
        .map(|n| entry.params.get(n).cloned().unwrap_or_default());
    Some((entry.name.clone(), params.collect()))
}

/// What `t` is at a top entry named `name` with the parameter record `params`.
#[inline]
fn eval(t: &Launch, name: &str, params: &[String]) -> Option<Value> {
    let bool = |t| match eval(t, name, params)? {
        Value::Bool(b) => Some(b),
        _ => None,
    };
    Some(match t {
        Launch::Literal(v) => v.clone(),
        Launch::RouteName => Value::str(name),
        Launch::Param(k) => Value::str(params.get(usize::from(*k))?),
        Launch::Eq(a, b) => Value::Bool(eval(a, name, params)? == eval(b, name, params)?),
        Launch::Not(a) => Value::Bool(!bool(a)?),
        Launch::If(c, a, b) => eval(if bool(c)? { a } else { b }, name, params)?,
    })
}
