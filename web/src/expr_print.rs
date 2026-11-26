use super::{
    entry, extent_checks, function, function_helper, known, opcode, Checked, Disposition, Entry,
    Helper,
};
use crate::plan::Plan;
use crate::resource::{guarded, quote};
use exact_plan::{Code, Opcode, Stdlib, TypeKind, Value};

/// `form` with `{0}`, `{1}` and `{2}` replaced by the arguments, in one pass.
pub(crate) fn print(form: &str, args: &[impl AsRef<str>]) -> String {
    let mut out = String::new();
    let mut rest = form;
    while let Some(at) = rest.find('{') {
        out.push_str(&rest[..at]);
        match rest[at + 1..]
            .split_once('}')
            .and_then(|(n, after)| Some((args.get(n.parse::<usize>().ok()?)?, after)))
        {
            Some((arg, after)) => {
                out.push_str(arg.as_ref());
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

pub(crate) fn conditional(condition: &str, yes: &str, no: &str) -> String {
    format!("({condition}?{yes}:{no})")
}

pub(crate) fn primitive_arity(op: Opcode) -> Option<usize> {
    match op {
        Opcode::Neg | Opcode::Not => Some(1),
        Opcode::Add
        | Opcode::Concat
        | Opcode::Sub
        | Opcode::Mul
        | Opcode::Div
        | Opcode::Rem
        | Opcode::Eq
        | Opcode::Ne
        | Opcode::Lt
        | Opcode::Le
        | Opcode::Gt
        | Opcode::Ge => Some(2),
        _ => None,
    }
}

pub(crate) fn primitive(op: Opcode, args: &[impl AsRef<str>], scalar: bool) -> String {
    if matches!(op, Opcode::Eq | Opcode::Ne) {
        let (a, b) = (args[0].as_ref(), args[1].as_ref());
        match (op, scalar) {
            (Opcode::Eq, true) => format!("({a}==={b})"),
            (Opcode::Ne, true) => format!("({a}!=={b})"),
            (Opcode::Eq, false) => format!("(equal({a},{b}))"),
            _ => format!("(!equal({a},{b}))"),
        }
    } else {
        let Disposition::Lowered(form) = opcode(op) else {
            unreachable!("primitive opcode {op:?}");
        };
        print(form, args)
    }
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

/// Apply the runner's standard function to arguments the build knows.
pub(crate) fn fold_function(plan: &Plan, f: Stdlib, args: &[Value]) -> Option<Value> {
    if f.arity() == 0 || f == Stdlib::PerformanceNow {
        return None;
    }
    exact_runner::stdlib::call(f, args, 0., plan, None, None, None).ok()
}

pub(crate) fn event_argument(
    plan: &Plan,
    param: &exact_plan::ParamsRow,
    code: Code,
    value: String,
) -> String {
    let ty = plan.type_(param.ty);
    if !plan.str(param.name).starts_with('@')
        && ty.kind == TypeKind::Option
        && ty
            .elem
            .is_some_and(|id| plan.type_(id).kind == TypeKind::Number)
        && guarded(plan, Some(code))
    {
        plan.facts.expr_finite.set(true);
        format!("finite({value},{})", quote(plan.str(param.name)))
    } else {
        value
    }
}

/// A standard call, folded where its arguments are constant, else printed by its disposition.
pub(super) fn call(
    plan: &Plan,
    stack: &mut Vec<Entry>,
    id: u32,
    traps: &mut bool,
    analysed: Option<&Entry>,
) -> Checked<Entry> {
    let f = Stdlib::from_wire(id as u8).ok_or("resource standard function")?;
    let args = stack.split_off(stack.len().checked_sub(f.arity()).ok_or("call arguments")?);
    let folded = match analysed {
        Some(value) => value.value.clone(),
        None => {
            let constant: Option<Vec<Value>> = args.iter().map(|arg| arg.value.clone()).collect();
            constant.and_then(|args| fold_function(plan, f, &args))
        }
    };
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
            if let Some(helper) = function_helper(f) {
                *traps |= matches!(helper, Helper::Range);
                helper.require(plan);
            }
            let option = optional_result(f);
            Ok(Entry {
                option,
                extent: extent_checks(args.iter().filter_map(|arg| arg.extent.clone())),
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
