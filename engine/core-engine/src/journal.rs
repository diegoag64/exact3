use super::*;
use exact_plan::{SlotsId, Value};

pub(super) fn initial_writes(plan: &Plan, session: &Session<'_>) -> Vec<Write> {
    plan.slots
        .iter()
        .enumerate()
        .filter(|(_, s)| s.owner.is_none())
        .map(|(index, _)| {
            let slot = SlotsId(index as u32);
            write(plan, slot, session.slot(slot).expect("settled root slot"))
        })
        .collect()
}

pub(super) fn write(plan: &Plan, slot: SlotsId, value: &Value) -> Write {
    let mut text = String::new();
    untyped(value, &mut text);
    Write {
        slot: plan.str(plan.slot(slot).name).into(),
        value: text,
        source: None,
    }
}

/// A value as the current engine's record writes it: records positional, an integral
/// number under 10^15 as an integer and any other as its shortest decimal, and only `"`,
/// `\`, and control bytes escaped.
fn untyped(value: &Value, out: &mut String) {
    use exact_num::Piece;
    match value {
        Value::Number(n) if !n.is_finite() => out.push_str("null"),
        Value::Number(n) if *n == n.trunc() && n.abs() < 1e15 => (*n as i64).push_to(out),
        Value::Number(n) => exact_num::Shortest(*n).push_to(out),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        s @ exact_plan::str_value!() => quote(s.text(), out),
        Value::Unit | Value::Option(None) => out.push_str("null"),
        Value::Option(Some(v)) => untyped(v, out),
        Value::List(values) | Value::Record(values) => {
            out.push('[');
            for (i, v) in values.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                untyped(v, out);
            }
            out.push(']');
        }
    }
}

fn quote(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}
