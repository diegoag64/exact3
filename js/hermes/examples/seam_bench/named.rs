//! The baseline decoder builds the two maps used by the named typed wire.

use super::{BTreeMap, Shape, Value, WireReader};

pub(super) fn record(
    reader: &mut WireReader<'_>,
    count: u32,
    named: &[(String, Shape)],
    depth: usize,
) -> Result<Value, String> {
    let mut typed_map: BTreeMap<String, Value> = BTreeMap::new();
    let shape_map: BTreeMap<&str, &Shape> = named.iter().map(|(k, s)| (k.as_str(), s)).collect();
    for _ in 0..count {
        let key = reader.read_str()?;
        let field_shape = shape_map
            .get(key.as_str())
            .ok_or_else(|| format!("field `{key}` is not in the shape"))?;
        let val = reader.read_value(Some(field_shape), depth + 1)?;
        if typed_map.insert(key, val).is_some() {
            return Err("duplicate field in returned record".into());
        }
    }
    let mut out = Vec::with_capacity(named.len());
    for (name, _) in named {
        let val = typed_map
            .remove(name)
            .ok_or_else(|| format!("missing required record field `{name}`"))?;
        out.push(val);
    }
    Ok(Value::record(out))
}
