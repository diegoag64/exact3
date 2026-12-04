//! Direct Rust <-> C++ JSI binary wire codec guided by `exact_plan::Value` and
//! `exact_js_value::Shape` — zero JSON double-serialization (LLP 1198 D3; W4).

use exact_hermes_sys::{
    EXACT_WIRE_ARRAY, EXACT_WIRE_BOOL, EXACT_WIRE_F64, EXACT_WIRE_OBJECT, EXACT_WIRE_OPTION,
    EXACT_WIRE_RECORD, EXACT_WIRE_STR, EXACT_WIRE_UNIT,
};
use exact_js_api::CallSignature;
use exact_js_value::Shape;
use exact_plan::Value;
use std::collections::{BTreeMap, BTreeSet};

#[cfg(feature = "seam-bench")]
#[path = "../examples/seam_bench/named.rs"]
mod named;

pub(crate) const MAX_DEPTH: usize = 64;

fn shape_tag(shape: &Shape) -> u8 {
    match shape {
        Shape::Unit => EXACT_WIRE_UNIT,
        Shape::Bool => EXACT_WIRE_BOOL,
        Shape::Number => EXACT_WIRE_F64,
        Shape::String => EXACT_WIRE_STR,
        Shape::List(_) => EXACT_WIRE_ARRAY,
        Shape::Record(_) => EXACT_WIRE_RECORD,
        Shape::Option(_) => EXACT_WIRE_OPTION,
    }
}

fn layers(shape: &Shape) -> impl Iterator<Item = &Shape> {
    std::iter::successors(Some(shape), |shape| match shape {
        Shape::List(inner) | Shape::Option(inner) => Some(inner.as_ref()),
        _ => None,
    })
}

// A recordless reply is a linear chain of tags borrowed for the call.
pub(crate) fn reply_tags(shape: &Shape) -> Result<[u8; MAX_DEPTH + 1], String> {
    let mut tags = [u8::MAX; MAX_DEPTH + 1];
    for (depth, shape) in layers(shape).enumerate() {
        *tags
            .get_mut(depth)
            .ok_or("a wire shape nests deeper than 64")? = shape_tag(shape);
    }
    Ok(tags)
}

// The runtime receives a postorder table followed by the argument and reply roots.
// A list, option or field references an earlier row. Equal shapes share a row.
pub(crate) fn encode_signature(signature: &CallSignature) -> Result<Vec<u8>, String> {
    let mut has_record = false;
    for root in signature.args.iter().chain(&signature.result) {
        for (depth, shape) in layers(root).enumerate() {
            if depth > MAX_DEPTH {
                return Err("a wire shape nests deeper than 64".into());
            }
            has_record |= matches!(shape, Shape::Record(_));
        }
    }
    if !has_record {
        return Ok(Vec::new());
    }
    let mut table = vec![0; 4];
    let mut rows = Vec::new();
    let mut roots = (signature.args.len() as u32).to_le_bytes().to_vec();
    for arg in &signature.args {
        let index = encode_shape(arg, &mut rows, &mut table, 0)?;
        push_u32(&mut roots, index);
    }
    let result = signature
        .result
        .as_ref()
        .map(|shape| encode_shape(shape, &mut rows, &mut table, 0))
        .transpose()?;
    push_u32(&mut roots, result.unwrap_or(u32::MAX));
    table[..4].copy_from_slice(&(rows.len() as u32).to_le_bytes());
    table.extend(roots);
    Ok(table)
}

fn encode_shape<'a>(
    shape: &'a Shape,
    rows: &mut Vec<(&'a Shape, usize)>,
    table: &mut Vec<u8>,
    depth: usize,
) -> Result<u32, String> {
    if depth > MAX_DEPTH {
        return Err("a wire shape nests deeper than 64".into());
    }
    if let Some(index) = rows.iter().position(|(row, _)| *row == shape) {
        if depth + rows[index].1 > MAX_DEPTH {
            return Err("a wire shape nests deeper than 64".into());
        }
        return Ok(index as u32);
    }
    let mut height = 0;
    let mut row = vec![shape_tag(shape)];
    match shape {
        Shape::List(inner) | Shape::Option(inner) => {
            let child = encode_shape(inner, rows, table, depth + 1)?;
            height = 1 + rows[child as usize].1;
            push_u32(&mut row, child);
        }
        Shape::Record(fields) => {
            push_u32(&mut row, fields.len() as u32);
            let mut seen = BTreeSet::new();
            for (name, field) in fields {
                if !seen.insert(name) {
                    return Err(format!("duplicate record field {name:?}"));
                }
                push_str(&mut row, name);
                let child = encode_shape(field, rows, table, depth + 1)?;
                height = height.max(1 + rows[child as usize].1);
                push_u32(&mut row, child);
            }
        }
        _ => {}
    }
    let index = rows.len() as u32;
    rows.push((shape, height));
    table.extend(row);
    Ok(index)
}

pub(crate) fn encode_args(args: &[Value], shapes: Option<&[Shape]>) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    push_u32(&mut out, args.len() as u32);
    for (idx, val) in args.iter().enumerate() {
        let shape = shapes.and_then(|s| s.get(idx));
        encode_value(&mut out, val, shape, 0).map_err(|why| format!("$[{idx}]{why}"))?;
    }
    Ok(out)
}

fn encode_value(
    out: &mut Vec<u8>,
    val: &Value,
    shape: Option<&Shape>,
    depth: usize,
) -> Result<(), String> {
    if depth > MAX_DEPTH {
        return Err("argument nests deeper than 64".into());
    }
    match (val, shape) {
        (Value::Number(n), None | Some(Shape::Number)) => {
            if !n.is_finite() {
                return Err(": non-finite number argument".into());
            }
            out.push(EXACT_WIRE_F64);
            out.extend_from_slice(&n.to_le_bytes());
        }
        (Value::Bool(b), None | Some(Shape::Bool)) => {
            out.push(EXACT_WIRE_BOOL);
            out.push(u8::from(*b));
        }
        (Value::HeapStr(_) | Value::InlineStr(_), None | Some(Shape::String)) => {
            out.push(EXACT_WIRE_STR);
            push_str(out, val.as_str().expect("string variant"));
        }
        (Value::Unit, None | Some(Shape::Unit))
        | (Value::Option(None), None | Some(Shape::Option(_))) => {
            out.push(EXACT_WIRE_UNIT);
        }
        (Value::Option(Some(inner)), Some(Shape::Option(inner_shape))) => {
            encode_value(out, inner, Some(inner_shape), depth + 1)?;
        }
        (Value::Option(Some(inner)), None) => {
            encode_value(out, inner, None, depth + 1)?;
        }
        (Value::List(items), None | Some(Shape::List(_))) => {
            let elem = match shape {
                Some(Shape::List(inner)) => Some(inner.as_ref()),
                _ => None,
            };
            out.push(EXACT_WIRE_ARRAY);
            push_u32(out, items.len() as u32);
            for (index, item) in items.iter().enumerate() {
                encode_value(out, item, elem, depth + 1)
                    .map_err(|why| format!("[{index}]{why}"))?;
            }
        }
        (Value::Record(fields), Some(Shape::Record(named))) => {
            if let Some((missing, _)) = named.get(fields.len()) {
                return Err(format!(
                    "{}: missing required record field",
                    field_path(missing)
                ));
            }
            if fields.len() > named.len() {
                return Err(format!(": expected {} record slots", named.len()));
            }
            out.push(EXACT_WIRE_RECORD);
            for (field_val, (name, field_shape)) in fields.iter().zip(named) {
                encode_value(out, field_val, Some(field_shape), depth + 1)
                    .map_err(|why| format!("{}{why}", field_path(name)))?;
            }
        }
        (Value::Record(fields), None) => {
            out.push(EXACT_WIRE_ARRAY);
            push_u32(out, fields.len() as u32);
            for field in fields.iter() {
                encode_value(out, field, None, depth + 1)?;
            }
        }
        (_, Some(expected)) => return Err(format!(": expected {expected:?}")),
    }
    Ok(())
}

fn field_path(name: &str) -> String {
    let mut bytes = name.bytes();
    let start = |b: u8| b.is_ascii_alphabetic() || b == b'_' || b == b'$';
    if bytes.next().is_some_and(start) && bytes.all(|b| start(b) || b.is_ascii_digit()) {
        format!(".{name}")
    } else {
        format!("[{name:?}]")
    }
}

pub(crate) fn decode_value(bytes: &[u8], shape: Option<&Shape>) -> Result<Value, String> {
    WireReader(bytes).read_value(shape, 0)
}

struct WireReader<'a>(&'a [u8]);

impl<'a> WireReader<'a> {
    fn take(&mut self, len: usize, truncated: &str) -> Result<&'a [u8], String> {
        let (bytes, rest) = self.0.split_at_checked(len).ok_or(truncated)?;
        self.0 = rest;
        Ok(bytes)
    }

    fn read_u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1, "truncated wire value")?[0])
    }

    fn read_u32(&mut self) -> Result<u32, String> {
        let bytes = self.take(4, "truncated wire u32")?;
        Ok(u32::from_le_bytes(
            bytes.try_into().expect("four wire bytes"),
        ))
    }

    fn read_f64(&mut self) -> Result<f64, String> {
        let bytes = self.take(8, "truncated wire f64")?;
        Ok(f64::from_le_bytes(
            bytes.try_into().expect("eight wire bytes"),
        ))
    }

    fn read_str(&mut self) -> Result<String, String> {
        let len = self.read_u32()? as usize;
        std::str::from_utf8(self.take(len, "truncated wire str")?)
            .map(ToOwned::to_owned)
            .map_err(|e| format!("invalid UTF-8 from JS: {e}"))
    }

    fn read_value(&mut self, shape: Option<&Shape>, depth: usize) -> Result<Value, String> {
        if depth > MAX_DEPTH {
            return Err("return value nests deeper than 64".into());
        }
        if let Some(Shape::Option(inner)) = shape {
            if let Some((&EXACT_WIRE_UNIT, tail)) = self.0.split_first() {
                self.0 = tail;
                return Ok(Value::Option(None));
            }
            return Ok(Value::some(self.read_value(Some(inner), depth + 1)?));
        }
        let tag = self.read_u8()?;
        let named = cfg!(feature = "seam-bench") && tag == EXACT_WIRE_OBJECT;
        if let Some(shape) = shape {
            if tag != shape_tag(shape) && !(named && matches!(shape, Shape::Record(_))) {
                return Err(format!("expected {shape:?}, got wire tag {tag}"));
            }
        }
        match tag {
            EXACT_WIRE_UNIT => Ok(Value::Unit),
            EXACT_WIRE_BOOL => Ok(Value::Bool(self.read_u8()? != 0)),
            EXACT_WIRE_F64 => match self.read_f64()? {
                n if n.is_finite() => Ok(Value::Number(n)),
                _ => Err("non-finite number returned from JS".into()),
            },
            EXACT_WIRE_STR => Ok(Value::str(&self.read_str()?)),
            EXACT_WIRE_ARRAY => {
                let count = self.read_u32()? as usize;
                let elem_shape = match shape {
                    Some(Shape::List(inner)) => Some(inner.as_ref()),
                    _ => None,
                };
                let mut items = Vec::with_capacity(count);
                for _ in 0..count {
                    items.push(self.read_value(elem_shape, depth + 1)?);
                }
                Ok(Value::list(items))
            }
            EXACT_WIRE_RECORD => {
                let Some(Shape::Record(fields)) = shape else {
                    return Err("unexpected record".into());
                };
                let mut values = Vec::with_capacity(fields.len());
                for (_, field) in fields {
                    values.push(self.read_value(Some(field), depth + 1)?);
                }
                Ok(Value::record(values))
            }
            EXACT_WIRE_OBJECT => {
                let count = self.read_u32()?;
                #[cfg(feature = "seam-bench")]
                if let Some(Shape::Record(fields)) = shape {
                    return named::record(self, count, fields, depth);
                }
                let mut map = BTreeMap::new();
                for _ in 0..count {
                    let key = self.read_str()?;
                    let val = self.read_value(None, depth + 1)?;
                    map.insert(key, val);
                }
                Ok(Value::record(map.into_values().collect()))
            }
            other => Err(format!("unknown wire tag {other}")),
        }
    }
}

pub(crate) fn push_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

pub(crate) fn push_str(out: &mut Vec<u8>, s: &str) {
    push_u32(out, s.len() as u32);
    out.extend_from_slice(s.as_bytes());
}
