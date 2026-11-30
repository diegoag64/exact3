//! Direct Rust <-> QuickJS-NG `JSValue` conversion guided by `exact_plan::Value`
//! and `exact_js_value::Shape` — zero JSON double-serialization (LLP 1198 D3; W4).

use exact_js_value::Shape;
use exact_plan::Value;
use rquickjs_sys::{
    self as qjs, JSContext, JSPropertyEnum, JSValue, JS_FALSE, JS_GPN_ENUM_ONLY,
    JS_GPN_STRING_MASK, JS_NULL, JS_TRUE,
};
use std::collections::BTreeMap;
use std::ffi::c_char;
use std::rc::Rc;

const MAX_DEPTH: usize = 64;

pub(crate) unsafe fn value_to_js(
    ctx: *mut JSContext,
    val: &Value,
    shape: Option<&Shape>,
    depth: usize,
) -> Result<JSValue, String> {
    if depth > MAX_DEPTH {
        return Err("argument nests deeper than 64".into());
    }
    match (val, shape) {
        (Value::Number(n), _) => {
            if !n.is_finite() {
                return Err("non-finite number argument".into());
            }
            Ok(qjs::JS_NewFloat64(*n))
        }
        (Value::Bool(b), _) => Ok(if *b { JS_TRUE } else { JS_FALSE }),
        (Value::HeapStr(_) | Value::InlineStr(_), _) => {
            let s = val.as_str().unwrap_or_default();
            let jv = qjs::JS_NewStringLen(ctx, s.as_ptr() as *const c_char, s.len() as qjs::size_t);
            if qjs::JS_IsException(jv) {
                return Err("failed to allocate JS string".into());
            }
            Ok(jv)
        }
        (Value::Unit, _) | (Value::Option(None), _) => Ok(JS_NULL),
        (Value::Option(Some(inner)), Some(Shape::Option(inner_shape))) => {
            value_to_js(ctx, inner, Some(inner_shape), depth + 1)
        }
        (Value::Option(Some(inner)), _) => value_to_js(ctx, inner, None, depth + 1),
        (Value::List(items), Some(Shape::List(elem_shape))) => {
            list_to_js(ctx, items.iter(), Some(elem_shape), depth + 1)
        }
        (Value::List(items), _) => list_to_js(ctx, items.iter(), None, depth + 1),
        (Value::Record(fields), Some(Shape::Record(named))) => {
            if fields.len() != named.len() {
                return Err(format!(
                    "record has {} fields, shape declares {}",
                    fields.len(),
                    named.len()
                ));
            }
            let obj = qjs::JS_NewObject(ctx);
            if qjs::JS_IsException(obj) {
                return Err("failed to allocate JS object".into());
            }
            for (field_val, (name, field_shape)) in fields.iter().zip(named.iter()) {
                let atom = qjs::JS_NewAtomLen(
                    ctx,
                    name.as_ptr() as *const c_char,
                    name.len() as qjs::size_t,
                );
                let jv = match value_to_js(ctx, field_val, Some(field_shape), depth + 1) {
                    Ok(v) => v,
                    Err(e) => {
                        qjs::JS_FreeAtom(ctx, atom);
                        qjs::JS_FreeValue(ctx, obj);
                        return Err(e);
                    }
                };
                let rc = qjs::JS_SetProperty(ctx, obj, atom, jv);
                qjs::JS_FreeAtom(ctx, atom);
                if rc < 0 {
                    qjs::JS_FreeValue(ctx, obj);
                    return Err("failed to set JS record property".into());
                }
            }
            Ok(obj)
        }
        (Value::Record(fields), _) => list_to_js(ctx, fields.iter(), None, depth + 1),
    }
}

unsafe fn list_to_js<'a>(
    ctx: *mut JSContext,
    items: impl Iterator<Item = &'a Value>,
    elem_shape: Option<&Shape>,
    depth: usize,
) -> Result<JSValue, String> {
    let arr = qjs::JS_NewArray(ctx);
    if qjs::JS_IsException(arr) {
        return Err("failed to allocate JS array".into());
    }
    for (idx, item) in items.enumerate() {
        let jv = match value_to_js(ctx, item, elem_shape, depth) {
            Ok(v) => v,
            Err(e) => {
                qjs::JS_FreeValue(ctx, arr);
                return Err(e);
            }
        };
        if qjs::JS_SetPropertyUint32(ctx, arr, idx as u32, jv) < 0 {
            qjs::JS_FreeValue(ctx, arr);
            return Err("failed to populate JS array".into());
        }
    }
    Ok(arr)
}

pub(crate) unsafe fn js_to_value(
    ctx: *mut JSContext,
    val: JSValue,
    shape: Option<&Shape>,
    depth: usize,
) -> Result<Value, String> {
    if depth > MAX_DEPTH {
        return Err("return value nests deeper than 64".into());
    }
    if let Some(Shape::Option(inner)) = shape {
        if qjs::JS_IsNull(val) || qjs::JS_IsUndefined(val) {
            return Ok(Value::Option(None));
        }
        return Ok(Value::Option(Some(Rc::new(js_to_value(
            ctx,
            val,
            Some(inner),
            depth + 1,
        )?))));
    }
    if qjs::JS_IsNull(val) || qjs::JS_IsUndefined(val) {
        return match shape {
            None | Some(Shape::Unit) => Ok(Value::Unit),
            Some(expected) => Err(format!("expected {expected:?}, got null")),
        };
    }
    if qjs::JS_IsBool(val) {
        return match shape {
            None | Some(Shape::Bool) => Ok(Value::Bool(qjs::JS_ToBool(ctx, val) != 0)),
            Some(expected) => Err(format!("expected {expected:?}, got bool")),
        };
    }
    if qjs::JS_IsNumber(val) {
        let mut n = 0.0f64;
        if qjs::JS_ToFloat64(ctx, &mut n, val) < 0 {
            return Err("failed to read JS number".into());
        }
        if !n.is_finite() {
            return Err("non-finite number cannot cross boundary".into());
        }
        return match shape {
            None | Some(Shape::Number) => Ok(Value::Number(n)),
            Some(expected) => Err(format!("expected {expected:?}, got number")),
        };
    }
    if qjs::JS_IsString(val) {
        let s = js_to_rust_string(ctx, val)?;
        return match shape {
            None | Some(Shape::String) => Ok(Value::str(&s)),
            Some(expected) => Err(format!("expected {expected:?}, got string")),
        };
    }
    if qjs::JS_IsArray(val) {
        let mut len: i64 = 0;
        if qjs::JS_GetLength(ctx, val, &mut len) < 0 {
            return Err("failed to read JS array length".into());
        }
        let elem_shape = match shape {
            None => None,
            Some(Shape::List(inner)) => Some(inner.as_ref()),
            Some(expected) => return Err(format!("expected {expected:?}, got array")),
        };
        let mut items = Vec::with_capacity((len as usize).min(1024));
        for i in 0..len {
            let item = qjs::JS_GetPropertyInt64(ctx, val, i);
            if qjs::JS_IsException(item) {
                return Err("exception reading JS array element".into());
            }
            let decoded = js_to_value(ctx, item, elem_shape, depth + 1);
            qjs::JS_FreeValue(ctx, item);
            items.push(decoded?);
        }
        return Ok(Value::list(items));
    }
    if qjs::JS_IsObject(val) {
        let mut props: *mut JSPropertyEnum = std::ptr::null_mut();
        let mut count: u32 = 0;
        let flags = (JS_GPN_STRING_MASK | JS_GPN_ENUM_ONLY) as i32;
        if qjs::JS_GetOwnPropertyNames(ctx, &mut props, &mut count, val, flags) < 0 {
            return Err("failed to enumerate JS object properties".into());
        }
        let result = (|| {
            let entries = if count == 0 {
                &[]
            } else {
                std::slice::from_raw_parts(props, count as usize)
            };
            match shape {
                Some(Shape::Record(declared)) => {
                    let shape_map: BTreeMap<&str, &Shape> =
                        declared.iter().map(|(k, s)| (k.as_str(), s)).collect();
                    let mut map: BTreeMap<String, Value> = BTreeMap::new();
                    for entry in entries {
                        let key = atom_to_string(ctx, entry.atom)?;
                        let field_shape = shape_map
                            .get(key.as_str())
                            .copied()
                            .ok_or_else(|| format!("field `{key}` is not in the shape"))?;
                        let prop = qjs::JS_GetProperty(ctx, val, entry.atom);
                        if qjs::JS_IsException(prop) {
                            return Err(format!("exception reading field `{key}`"));
                        }
                        let decoded = js_to_value(ctx, prop, Some(field_shape), depth + 1);
                        qjs::JS_FreeValue(ctx, prop);
                        map.insert(key, decoded.map_err(|e| format!("field `{e}`"))?);
                    }
                    let mut fields = Vec::with_capacity(declared.len());
                    for (name, _) in declared {
                        let v = map
                            .remove(name.as_str())
                            .ok_or_else(|| format!("field `{name}` is missing"))?;
                        fields.push(v);
                    }
                    Ok(Value::record(fields))
                }
                None => {
                    let mut fields = Vec::with_capacity(entries.len());
                    for entry in entries {
                        let prop = qjs::JS_GetProperty(ctx, val, entry.atom);
                        if qjs::JS_IsException(prop) {
                            return Err("exception reading JS object property".into());
                        }
                        let decoded = js_to_value(ctx, prop, None, depth + 1);
                        qjs::JS_FreeValue(ctx, prop);
                        fields.push(decoded?);
                    }
                    Ok(Value::record(fields))
                }
                Some(expected) => Err(format!("expected {expected:?}, got object")),
            }
        })();
        qjs::JS_FreePropertyEnum(ctx, props, count);
        return result;
    }
    Err("unsupported JS return value type".into())
}

pub(crate) unsafe fn js_to_rust_string(
    ctx: *mut JSContext,
    val: JSValue,
) -> Result<String, String> {
    let mut len: usize = 0;
    let ptr = qjs::JS_ToCStringLen(ctx, &mut len, val);
    if ptr.is_null() {
        return Err("failed to convert JS value to UTF-8".into());
    }
    let slice = std::slice::from_raw_parts(ptr as *const u8, len);
    let out = String::from_utf8_lossy(slice).into_owned();
    qjs::JS_FreeCString(ctx, ptr);
    Ok(out)
}

unsafe fn atom_to_string(ctx: *mut JSContext, atom: qjs::JSAtom) -> Result<String, String> {
    let mut len: qjs::size_t = 0;
    let ptr = qjs::JS_AtomToCStringLen(ctx, &mut len, atom);
    if ptr.is_null() {
        return Err("failed to read JS property name".into());
    }
    let slice = std::slice::from_raw_parts(ptr as *const u8, len as usize);
    let out = String::from_utf8_lossy(slice).into_owned();
    qjs::JS_FreeCString(ctx, ptr);
    Ok(out)
}
