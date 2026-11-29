//! The declared HTTP source link for format-6 plans.
#![forbid(unsafe_code)]

use exact_core_data::{FetchLink, HttpRequest};
use exact_js_value::Shape;

mod select;
use exact_plan::{FetchesRow, Plan, TypesId, Value};
pub use select::Counts;
use serde_json::Value as Json;
use std::fmt::Write;

pub const FETCHES: FetchLink = FetchLink { request, reply };

fn request(plan: &Plan, row: &FetchesRow, args: &[Value]) -> Option<HttpRequest> {
    let fields: Vec<_> = plan.fetch_parts(row.params).map(|(n, _)| n).collect();
    let argument = |name: &str| {
        let value = args.get(fields.iter().position(|&field| field == name)?)?;
        match value {
            Value::Number(n) => Some(exact_num::js(*n)),
            Value::Bool(b) => Some(b.to_string()),
            _ => value.as_str().map(str::to_owned),
        }
    };
    let url = expand(plan.str(row.url), |name| argument(name).map(|s| encode(&s)))?;
    let mut headers = Vec::new();
    for (name, expression) in plan.fetch_parts(row.headers) {
        let value = expand(expression, argument)?;
        if value.contains(['\r', '\n', '\0']) {
            return None;
        }
        headers.push((name.to_owned(), value));
    }
    fn default_header(headers: &mut Vec<(String, String)>, key: &str) {
        if !headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case(key))
        {
            headers.push((key.to_owned(), "application/json".into()));
        }
    }
    default_header(&mut headers, "Accept");
    let mut body = String::new();
    let encoding = plan.str(row.body);
    if !encoding.is_empty() {
        let signature = &plan.sources[row.source.0 as usize];
        let mut variables = serde_json::Map::new();
        for ((name, arg), ty) in fields.into_iter().zip(args).zip(signature.params.iter()) {
            let shape = Shape::from_plan(plan, plan.source_param(ty).ty).ok()?;
            variables.insert(name.into(), exact_js_value::to_json(arg, &shape).ok()?);
        }
        let json = if encoding == "graphql" {
            serde_json::json!({ "query": plan.str(row.document), "variables": variables })
        } else {
            Json::Object(variables)
        };
        encode_json(&json, &mut body);
        default_header(&mut headers, "Content-Type");
    }
    Some(HttpRequest {
        method: plan.str(row.method).to_owned(),
        url,
        headers,
        body: body.into_bytes(),
    })
}

fn expand(template: &str, fill: impl Fn(&str) -> Option<String>) -> Option<String> {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some((text, argument)) = rest.split_once('{') {
        out.push_str(text);
        let (name, tail) = argument.split_once('}')?;
        out.push_str(&fill(name)?);
        rest = tail;
    }
    out.push_str(rest);
    Some(out)
}

fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            write!(out, "%{b:02X}").expect("write into a string");
        }
    }
    out
}

fn encode_json(json: &Json, out: &mut String) {
    match json {
        Json::Number(n) => exact_num::push_js(n.as_f64().expect("JSON number"), out),
        Json::Array(values) => {
            out.push('[');
            for (i, value) in values.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                encode_json(value, out);
            }
            out.push(']');
        }
        Json::Object(fields) => {
            out.push('{');
            for (i, (key, value)) in fields.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(key).expect("encode an object key"));
                out.push(':');
                encode_json(value, out);
            }
            out.push('}');
        }
        value => out.push_str(&value.to_string()),
    }
}

fn reply(
    plan: &Plan,
    row: &FetchesRow,
    ty: TypesId,
    body: &[u8],
    held: Option<&Value>,
) -> Option<Value> {
    decode(plan, row, ty, body, held).0
}

/// The reply projected against the destination type, with the work it took. What it
/// leaves equal to `held` is `held`'s own allocation; a value shared with `held` already
/// conforms.
pub fn decode(
    plan: &Plan,
    row: &FetchesRow,
    ty: TypesId,
    body: &[u8],
    held: Option<&Value>,
) -> (Option<Value>, select::Counts) {
    let refused = (None, select::Counts::default());
    let Ok(shape) = Shape::from_plan(plan, ty) else {
        return refused;
    };
    let path = plan.str(row.pointer);
    let pointer: Vec<String> = if path.is_empty() {
        Vec::new()
    } else {
        let Some(tokens) = path.strip_prefix('/') else {
            return refused;
        };
        tokens
            .split('/')
            .map(|token| token.replace("~1", "/").replace("~0", "~"))
            .collect()
    };
    let selection = select::Selection {
        pointer: &pointer,
        shape: &shape,
        errors: plan.str(row.body) == "graphql",
        held,
        #[cfg(test)]
        repeat: false,
    };
    let (value, counts) = select::select(body, &selection);
    (value.filter(|v| conforms(plan, ty, v, held)), counts)
}

/// Whether `v` conforms to `ty`; what it shares with `held`, which conforms, is not read.
fn conforms(plan: &Plan, ty: TypesId, v: &Value, held: Option<&Value>) -> bool {
    if held.is_some_and(|h| select::identical(v, h)) {
        return true;
    }
    let row = plan.type_(ty);
    match (row.kind, v, held) {
        (exact_plan::TypeKind::List, Value::List(items), Some(Value::List(kept))) => {
            let Some(elem) = row.elem else { return false };
            plan.list_length_violation(ty, items.len()).is_none()
                && (items.iter().enumerate()).all(|(i, x)| conforms(plan, elem, x, kept.get(i)))
        }
        _ => v.conforms(plan, ty),
    }
}
