use super::{entry, function, known, Checked, Disposition, Entry, Helper};
use crate::plan::Plan;
use crate::resource::quote;
use exact_plan::{Stdlib, Value};

/// `form` with `{0}`, `{1}` and `{2}` replaced by the arguments, in one pass.
pub(super) fn print(form: &str, args: &[Entry]) -> String {
    let mut out = String::new();
    let mut rest = form;
    while let Some(at) = rest.find('{') {
        out.push_str(&rest[..at]);
        match rest[at + 1..]
            .split_once('}')
            .and_then(|(n, after)| Some((args.get(n.parse::<usize>().ok()?)?, after)))
        {
            Some((arg, after)) => {
                out.push_str(&arg.js);
                rest = after;
            }
            None => {
                out.push('{');
                rest = &rest[at + 1..];
            }
        }
    }
    out + rest
}

/// A constant as script, where it has one.
pub(super) fn literal(v: &Value) -> Option<String> {
    match v {
        Value::Number(n) if n.is_finite() => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        Value::Option(None) => Some("null".into()),
        Value::Option(Some(v)) if !matches!(**v, Value::Option(_)) => literal(v),
        v => v.as_str().map(quote),
    }
}

/// Whether `f` answers an option.
pub(super) fn optional_result(f: Stdlib) -> bool {
    matches!(
        f,
        Stdlib::First
            | Stdlib::At
            | Stdlib::ParseNumber
            | Stdlib::CalendarDiff
            | Stdlib::ElementFromPoint
    )
}

/// A standard call, folded where its arguments are constant, else printed by its disposition.
pub(super) fn call(
    plan: &Plan,
    stack: &mut Vec<Entry>,
    id: u32,
    traps: &mut bool,
) -> Checked<Entry> {
    let f = Stdlib::from_wire(id as u8).ok_or("resource standard function")?;
    let args = stack.split_off(stack.len().checked_sub(f.arity()).ok_or("call arguments")?);
    let constant: Option<Vec<Value>> = args.iter().map(|a| a.value.clone()).collect();
    let folded = constant
        .filter(|_| f.arity() > 0 && f != Stdlib::PerformanceNow)
        .and_then(|args| exact_runner::stdlib::call(f, &args, 0., plan, None, None, None).ok());
    if let Some(folded) = folded.and_then(known) {
        return Ok(folded);
    }
    if f == Stdlib::ParseNumber {
        if let Some((row, index)) = &args[0].projection {
            Helper::Parsed.require(plan);
            return Ok(Entry {
                option: true,
                ..entry(format!("$parsed({row},{index})"), false)
            });
        }
    }
    if f.localized() && args.last().and_then(|a| a.value.as_ref()?.as_str()) != Some("") {
        return Err(format!(
            "resource standard function:{f:?} in a format locale's table"
        ));
    }
    let scalarless = [".value", ".failure"]
        .iter()
        .any(|s| args.first().is_some_and(|arg| arg.js.ends_with(s)));
    let lists = [
        Stdlib::Concat,
        Stdlib::Flat,
        Stdlib::Slice,
        Stdlib::Split,
        Stdlib::Range,
        Stdlib::SortBy,
    ];
    match function(f) {
        Disposition::Lowered(_) if f == Stdlib::ToString && (args[0].js == "v" || scalarless) => {
            Err("resource text needs a scalar projection".into())
        }
        Disposition::Lowered(form) => {
            let helper = match f {
                Stdlib::Slice => Some(Helper::Slice),
                Stdlib::ParseNumber => Some(Helper::Number),
                Stdlib::ToFixed => Some(Helper::Fixed),
                Stdlib::Range => Some(Helper::Range),
                Stdlib::FormatTime => Some(Helper::Time),
                Stdlib::SortBy => Some(Helper::Sort),
                _ => None,
            };
            if let Some(helper) = helper {
                *traps |= matches!(helper, Helper::Range);
                helper.require(plan);
            }
            let option = optional_result(f);
            Ok(Entry {
                option,
                ..entry(print(form, &args), !option && !lists.contains(&f))
            })
        }
        Disposition::Elsewhere(_) if plan.router.is_some() && f != Stdlib::PerformanceNow => {
            let mut args = args.into_iter().map(|a| a.js).collect();
            Ok(entry(crate::routes::call(plan, f, &mut args)?, false))
        }
        _ => Err(format!("resource standard function:{f:?}")),
    }
}
