use crate::support::V;
use serde_json::{Value, json};
pub(crate) fn decode(x: &Value) -> V {
    match x {
        Value::Null => V::Nil,
        Value::Bool(x) => V::Bool(*x),
        Value::String(x) => V::Str(x.clone()),
        Value::Array(xs) => V::Arr(xs.iter().map(decode).collect()),
        Value::Object(xs) => {
            let bits = xs
                .get("$bits")
                .and_then(Value::as_str)
                .expect("number bits required");
            V::Num(f64::from_bits(
                bits.parse().expect("decimal u64 bits required"),
            ))
        }
        _ => panic!("numbers require bits; fix the wire encoder"),
    }
}
pub(crate) fn encode(x: V) -> Value {
    match x {
        V::Nil => Value::Null,
        V::Bool(x) => json!(x),
        V::Str(x) => json!(x),
        V::Num(x) => json!({"$bits": x.to_bits().to_string()}),
        V::Arr(xs) => Value::Array(xs.into_iter().map(encode).collect()),
    }
}
