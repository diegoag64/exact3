//! Direct Rust <-> C++ JSI binary wire codec guided by `exact_plan::Value` and
//! `exact_js_value::Shape` — zero JSON double-serialization (LLP 1198 D3; W4).

use exact_hermes_sys::{
    EXACT_WIRE_ARRAY, EXACT_WIRE_BOOL, EXACT_WIRE_F64, EXACT_WIRE_OBJECT, EXACT_WIRE_STR,
    EXACT_WIRE_UNIT,
};
use exact_js_value::Shape;
use exact_plan::Value;
use std::collections::BTreeMap;
use std::rc::Rc;

const MAX_DEPTH: usize = 64;

pub(crate) fn encode_args(args: &[Value], shapes: Option<&[Shape]>) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    push_u32(&mut out, args.len() as u32);
    for (idx, val) in args.iter().enumerate() {
        let shape = shapes.and_then(|s| s.get(idx));
        encode_value(&mut out, val, shape, 0)?;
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
        (Value::Number(n), _) => {
            if !n.is_finite() {
                return Err("non-finite number argument".into());
            }
            out.push(EXACT_WIRE_F64);
            out.extend_from_slice(&n.to_le_bytes());
        }
        (Value::Bool(b), _) => {
            out.push(EXACT_WIRE_BOOL);
            out.push(u8::from(*b));
        }
        (Value::HeapStr(_) | Value::InlineStr(_), _) => {
            let s = val.as_str().unwrap_or_default();
            out.push(EXACT_WIRE_STR);
            push_str(out, s);
        }
        (Value::Unit, _) | (Value::Option(None), _) => {
            out.push(EXACT_WIRE_UNIT);
        }
        (Value::Option(Some(inner)), Some(Shape::Option(inner_shape))) => {
            encode_value(out, inner, Some(inner_shape), depth + 1)?;
        }
        (Value::Option(Some(inner)), _) => {
            encode_value(out, inner, None, depth + 1)?;
        }
        (Value::List(items), Some(Shape::List(elem_shape))) => {
            out.push(EXACT_WIRE_ARRAY);
            push_u32(out, items.len() as u32);
            for item in items.iter() {
                encode_value(out, item, Some(elem_shape), depth + 1)?;
            }
        }
        (Value::List(items), _) => {
            out.push(EXACT_WIRE_ARRAY);
            push_u32(out, items.len() as u32);
            for item in items.iter() {
                encode_value(out, item, None, depth + 1)?;
            }
        }
        (Value::Record(fields), Some(Shape::Record(named))) => {
            if fields.len() != named.len() {
                return Err(format!(
                    "record has {} fields, shape declares {}",
                    fields.len(),
                    named.len()
                ));
            }
            out.push(EXACT_WIRE_OBJECT);
            push_u32(out, named.len() as u32);
            for (field_val, (name, field_shape)) in fields.iter().zip(named.iter()) {
                push_str(out, name);
                encode_value(out, field_val, Some(field_shape), depth + 1)?;
            }
        }
        (Value::Record(fields), _) => {
            out.push(EXACT_WIRE_ARRAY);
            push_u32(out, fields.len() as u32);
            for field in fields.iter() {
                encode_value(out, field, None, depth + 1)?;
            }
        }
    }
    Ok(())
}

pub(crate) fn decode_value(bytes: &[u8], shape: Option<&Shape>) -> Result<Value, String> {
    let mut reader = WireReader { bytes, pos: 0 };
    reader.read_value(shape, 0)
}

struct WireReader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> WireReader<'a> {
    fn read_u8(&mut self) -> Result<u8, String> {
        let b = *self.bytes.get(self.pos).ok_or("truncated wire value")?;
        self.pos += 1;
        Ok(b)
    }

    fn read_u32(&mut self) -> Result<u32, String> {
        let end = self.pos.checked_add(4).ok_or("wire offset overflow")?;
        let slice = self.bytes.get(self.pos..end).ok_or("truncated wire u32")?;
        self.pos = end;
        Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
    }

    fn read_f64(&mut self) -> Result<f64, String> {
        let end = self.pos.checked_add(8).ok_or("wire offset overflow")?;
        let slice = self.bytes.get(self.pos..end).ok_or("truncated wire f64")?;
        self.pos = end;
        let mut raw = [0u8; 8];
        raw.copy_from_slice(slice);
        Ok(f64::from_le_bytes(raw))
    }

    fn read_str(&mut self) -> Result<String, String> {
        let len = self.read_u32()? as usize;
        let end = self.pos.checked_add(len).ok_or("wire string overflow")?;
        let slice = self.bytes.get(self.pos..end).ok_or("truncated wire str")?;
        self.pos = end;
        std::str::from_utf8(slice)
            .map(ToOwned::to_owned)
            .map_err(|e| format!("invalid UTF-8 from JS: {e}"))
    }

    fn read_value(&mut self, shape: Option<&Shape>, depth: usize) -> Result<Value, String> {
        if depth > MAX_DEPTH {
            return Err("return value nests deeper than 64".into());
        }
        let tag = self.read_u8()?;
        if let Some(Shape::Option(inner)) = shape {
            if tag == EXACT_WIRE_UNIT {
                return Ok(Value::Option(None));
            }
            // Rewind 1 byte and decode inner shape.
            self.pos -= 1;
            return Ok(Value::Option(Some(Rc::new(
                self.read_value(Some(inner), depth + 1)?,
            ))));
        }
        match tag {
            EXACT_WIRE_UNIT => match shape {
                None | Some(Shape::Unit) => Ok(Value::Unit),
                Some(expected) => Err(format!("expected {expected:?}, got null")),
            },
            EXACT_WIRE_BOOL => {
                let b = self.read_u8()? != 0;
                match shape {
                    None | Some(Shape::Bool) => Ok(Value::Bool(b)),
                    Some(expected) => Err(format!("expected {expected:?}, got bool")),
                }
            }
            EXACT_WIRE_F64 => {
                let n = self.read_f64()?;
                if !n.is_finite() {
                    return Err("non-finite number returned from JS".into());
                }
                match shape {
                    None | Some(Shape::Number) => Ok(Value::Number(n)),
                    Some(expected) => Err(format!("expected {expected:?}, got number")),
                }
            }
            EXACT_WIRE_STR => {
                let s = self.read_str()?;
                match shape {
                    None | Some(Shape::String) => Ok(Value::str(&s)),
                    Some(expected) => Err(format!("expected {expected:?}, got string")),
                }
            }
            EXACT_WIRE_ARRAY => {
                let count = self.read_u32()? as usize;
                let elem_shape = match shape {
                    None => None,
                    Some(Shape::List(inner)) => Some(inner.as_ref()),
                    Some(expected) => return Err(format!("expected {expected:?}, got array")),
                };
                let mut items = Vec::with_capacity(count);
                for _ in 0..count {
                    items.push(self.read_value(elem_shape, depth + 1)?);
                }
                Ok(Value::list(items))
            }
            EXACT_WIRE_OBJECT => {
                let count = self.read_u32()? as usize;
                match shape {
                    Some(Shape::Record(named)) => {
                        let mut raw_entries: BTreeMap<String, Vec<u8>> = BTreeMap::new();
                        // Read every property with untyped capture or direct typed pass.
                        let mut typed_map: BTreeMap<String, Value> = BTreeMap::new();
                        let shape_map: BTreeMap<&str, &Shape> =
                            named.iter().map(|(k, s)| (k.as_str(), s)).collect();
                        for _ in 0..count {
                            let key = self.read_str()?;
                            let field_shape = shape_map.get(key.as_str()).copied();
                            let val = self.read_value(field_shape, depth + 1)?;
                            typed_map.insert(key, val);
                        }
                        let _ = &mut raw_entries;
                        let mut out = Vec::with_capacity(named.len());
                        for (name, field_shape) in named {
                            let val = match typed_map.remove(name) {
                                Some(v) => v,
                                None => match field_shape {
                                    Shape::Option(_) => Value::Option(None),
                                    Shape::Unit => Value::Unit,
                                    _ => {
                                        return Err(format!(
                                            "missing required record field `{name}`"
                                        ))
                                    }
                                },
                            };
                            out.push(val);
                        }
                        Ok(Value::record(out))
                    }
                    None => {
                        let mut map = BTreeMap::new();
                        for _ in 0..count {
                            let key = self.read_str()?;
                            let val = self.read_value(None, depth + 1)?;
                            map.insert(key, val);
                        }
                        Ok(Value::record(map.into_values().collect()))
                    }
                    Some(expected) => Err(format!("expected {expected:?}, got object")),
                }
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
