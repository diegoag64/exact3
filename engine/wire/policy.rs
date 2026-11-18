use toml::Value;
pub fn flag(v: &Value, key: &str) -> bool {
    v.get(key).and_then(Value::as_bool).unwrap_or(false)
}
fn code(t: &Value, kind: &str, name: &str) -> i128 {
    t["enum"][kind]
        .as_array()
        .unwrap()
        .iter()
        .position(|v| v.as_str() == Some(name))
        .unwrap() as i128
}
/// Structured predicates lower directly; no reader parses source expressions.
pub fn emit(t: &Value, v: &Value, js: bool) -> String {
    if let Some(b) = v.as_bool() {
        return b.to_string();
    }
    if let Some(n) = v.as_integer() {
        return n.to_string();
    }
    let a = v.as_array().expect("predicate is a structured node");
    let s = |i: usize| a[i].as_str().unwrap();
    let e = |v: &Value| emit(t, v, js);
    match s(0) {
        "field" => match s(1) {
            "entry.present" => ["entry.is_some()", "entry !== undefined"][usize::from(js)].into(),
            "m.success()" if js => "m.failure === Failure.None".into(),
            "m.retiring_reply()" if js => {
                "kind === 2 && retiringFailures.includes(m.failure)".into()
            }
            field => field.into(),
        },
        "enum" => format!("{}{}{}", s(1), if js { "." } else { "::" }, s(2)),
        "kind" => t["message"][s(1)]["id"].to_string(),
        "all" | "any" => format!(
            "({})",
            a[1..]
                .iter()
                .map(e)
                .collect::<Vec<_>>()
                .join(if s(0) == "all" { " && " } else { " || " })
        ),
        "not" => format!("!({})", e(&a[1])),
        "eq" | "ne" | "le" => format!(
            "({} {} {})",
            e(&a[1]),
            match s(0) {
                "eq" => "==",
                "ne" => "!=",
                _ => "<=",
            },
            e(&a[2])
        ),
        op => panic!("unknown predicate {op}"),
    }
}
/// The case oracle evaluates data nodes against the described schedule, never generated text.
pub fn evaluate(t: &Value, c: &Value, v: &Value) -> i128 {
    if let Some(b) = v.as_bool() {
        return i128::from(b);
    }
    if let Some(n) = v.as_integer() {
        return n.into();
    }
    let a = v.as_array().unwrap();
    let s = |i: usize| a[i].as_str().unwrap();
    let ev = |i| evaluate(t, c, &a[i]);
    match s(0) {
        "not" => i128::from(ev(1) == 0),
        "all" => i128::from(a[1..].iter().all(|v| evaluate(t, c, v) != 0)),
        "any" => i128::from(a[1..].iter().any(|v| evaluate(t, c, v) != 0)),
        "eq" => i128::from(ev(1) == ev(2)),
        "ne" => i128::from(ev(1) != ev(2)),
        "le" => i128::from(ev(1) <= ev(2)),
        "enum" => code(t, s(1), s(2)),
        "kind" => t["message"][s(1)]["id"].as_integer().unwrap().into(),
        "field" => {
            let text = |k, d| c.get(k).and_then(Value::as_str).unwrap_or(d);
            let absent = flag(c, "unknown") || text("message", "Reply") == "Control";
            if let Some(field) = t["case_field"].get(s(1)) {
                let value = c.get(field[0].as_str().unwrap()).unwrap_or(&field[1]);
                return value
                    .as_integer()
                    .map(i128::from)
                    .unwrap_or_else(|| i128::from(value.as_bool().unwrap()));
            }
            match s(1) {
                "entry.present" => i128::from(!absent),
                "m.success()" => i128::from(
                    text("failure", "None") == "None" && text("message", "Reply") == "Reply",
                ),
                "m.retiring_reply()" => i128::from(
                    text("message", "Reply") == "Reply"
                        && t["protocol"]["retiring_failures"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .any(|v| v.as_str() == Some(text("failure", "None"))),
                ),
                "c.retired_generation" => {
                    if flag(c, "retired") {
                        3
                    } else {
                        0
                    }
                }
                "m.envelope.correlation" => {
                    if text("message", "Reply") == "Control" {
                        0
                    } else {
                        c.get("correlation")
                            .and_then(Value::as_integer)
                            .unwrap_or(11)
                            .into()
                    }
                }
                "kind" => t["message"][text("message", "Reply")]["id"]
                    .as_integer()
                    .unwrap()
                    .into(),
                "e.owner" => code(t, "Owner", text("owner", "Active")),
                "e.phase" => code(t, "Phase", text("phase", "Live")),
                field => panic!("unknown schedule field {field}"),
            }
        }
        op => panic!("unknown predicate {op}"),
    }
}
