//! Binary record encoding/decoding, pre-commit `DecodeBudget` validation, and
//! order-preserving NUL-safe secondary index key escaping for `store/collection`.
use crate::{CollectionError, Fields, OutboxOp};
use exact_engine_wire::{BudgetError, DecodeBudget};
use std::collections::BTreeMap;

pub(crate) fn validate_id(id: &str, budget: &DecodeBudget) -> Result<(), CollectionError> {
    if id.is_empty() {
        return Err(CollectionError::CorruptRecord("empty row id"));
    }
    budget.check_text(id.len())?;
    Ok(())
}

pub(crate) fn validate_fields(
    fields: &Fields,
    budget: &DecodeBudget,
) -> Result<Vec<u8>, CollectionError> {
    if fields.len() > budget.max_items {
        return Err(BudgetError {
            field: "max_items",
            value: fields.len(),
            limit: budget.max_items,
        }
        .into());
    }
    let mut encoded_len = 4usize;
    for (k, v) in fields {
        budget.check_text(k.len())?;
        encoded_len = encoded_len
            .checked_add(8)
            .and_then(|n| n.checked_add(k.len()))
            .and_then(|n| n.checked_add(v.len()))
            .ok_or(CollectionError::CorruptRecord("fields size overflow"))?;
        budget.check_bytes(encoded_len)?;
    }
    let bytes = encode_fields(fields);
    budget.check_bytes(bytes.len())?;
    let _ = decode_fields(&bytes, budget)?;
    Ok(bytes)
}

pub(crate) fn validate_op(
    op: &OutboxOp,
    budget: &DecodeBudget,
) -> Result<Vec<u8>, CollectionError> {
    match op {
        OutboxOp::Insert { temp_id, fields } => {
            validate_id(temp_id, budget)?;
            let _ = validate_fields(fields, budget)?;
        }
        OutboxOp::Patch { target_id, fields } => {
            validate_id(target_id, budget)?;
            let _ = validate_fields(fields, budget)?;
        }
        OutboxOp::Remove { target_id } => {
            validate_id(target_id, budget)?;
        }
    }
    let bytes = encode_op(op);
    budget.check_bytes(bytes.len())?;
    let _ = decode_op(&bytes, budget)?;
    Ok(bytes)
}

pub(crate) fn encode_fields(fields: &Fields) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(fields.len() as u32).to_le_bytes());
    for (k, v) in fields {
        out.extend_from_slice(&(k.len() as u32).to_le_bytes());
        out.extend_from_slice(k.as_bytes());
        out.extend_from_slice(&(v.len() as u32).to_le_bytes());
        out.extend_from_slice(v.as_bytes());
    }
    out
}

fn checked_slice<'a>(
    bytes: &'a [u8],
    at: &mut usize,
    len: usize,
) -> Result<&'a [u8], CollectionError> {
    let end = at
        .checked_add(len)
        .ok_or(CollectionError::CorruptRecord("offset overflow"))?;
    let slice = bytes
        .get(*at..end)
        .ok_or(CollectionError::CorruptRecord("truncated slice"))?;
    *at = end;
    Ok(slice)
}

fn read_u32(bytes: &[u8], at: &mut usize) -> Result<u32, CollectionError> {
    let s = checked_slice(bytes, at, 4)?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

pub(crate) fn decode_fields(
    bytes: &[u8],
    budget: &DecodeBudget,
) -> Result<Fields, CollectionError> {
    budget.check_bytes(bytes.len())?;
    let mut at = 0usize;
    let count = usize::try_from(read_u32(bytes, &mut at)?)
        .map_err(|_| CollectionError::CorruptRecord("field count overflow"))?;
    budget.check_items(count, bytes.len().saturating_sub(at))?;
    let mut out = BTreeMap::new();
    for _ in 0..count {
        let klen = usize::try_from(read_u32(bytes, &mut at)?)
            .map_err(|_| CollectionError::CorruptRecord("key len overflow"))?;
        budget.check_text(klen)?;
        budget.check_alloc(klen, bytes.len().saturating_sub(at))?;
        let k = std::str::from_utf8(checked_slice(bytes, &mut at, klen)?)
            .map_err(|_| CollectionError::CorruptRecord("utf8 key"))?
            .to_string();

        let vlen = usize::try_from(read_u32(bytes, &mut at)?)
            .map_err(|_| CollectionError::CorruptRecord("val len overflow"))?;
        budget.check_alloc(vlen, bytes.len().saturating_sub(at))?;
        let v = std::str::from_utf8(checked_slice(bytes, &mut at, vlen)?)
            .map_err(|_| CollectionError::CorruptRecord("utf8 val"))?
            .to_string();

        if out.insert(k, v).is_some() {
            return Err(CollectionError::CorruptRecord("duplicate field key"));
        }
    }
    if at != bytes.len() {
        return Err(CollectionError::CorruptRecord("trailing bytes in fields"));
    }
    Ok(out)
}

pub(crate) fn encode_op(op: &OutboxOp) -> Vec<u8> {
    let mut out = Vec::new();
    match op {
        OutboxOp::Insert { temp_id, fields } => {
            out.push(1);
            out.extend_from_slice(&(temp_id.len() as u32).to_le_bytes());
            out.extend_from_slice(temp_id.as_bytes());
            out.extend_from_slice(&encode_fields(fields));
        }
        OutboxOp::Patch { target_id, fields } => {
            out.push(2);
            out.extend_from_slice(&(target_id.len() as u32).to_le_bytes());
            out.extend_from_slice(target_id.as_bytes());
            out.extend_from_slice(&encode_fields(fields));
        }
        OutboxOp::Remove { target_id } => {
            out.push(3);
            out.extend_from_slice(&(target_id.len() as u32).to_le_bytes());
            out.extend_from_slice(target_id.as_bytes());
        }
    }
    out
}

pub(crate) fn decode_op(bytes: &[u8], budget: &DecodeBudget) -> Result<OutboxOp, CollectionError> {
    budget.check_bytes(bytes.len())?;
    let mut at = 0usize;
    let tag = *checked_slice(bytes, &mut at, 1)?
        .first()
        .ok_or(CollectionError::CorruptRecord("empty op"))?;
    let id_len = usize::try_from(read_u32(bytes, &mut at)?)
        .map_err(|_| CollectionError::CorruptRecord("op id len overflow"))?;
    if id_len == 0 {
        return Err(CollectionError::CorruptRecord("empty op id"));
    }
    budget.check_text(id_len)?;
    budget.check_alloc(id_len, bytes.len().saturating_sub(at))?;
    let id = std::str::from_utf8(checked_slice(bytes, &mut at, id_len)?)
        .map_err(|_| CollectionError::CorruptRecord("op id utf8"))?
        .to_string();
    let rest = &bytes[at..];
    match tag {
        1 => Ok(OutboxOp::Insert {
            temp_id: id,
            fields: decode_fields(rest, budget)?,
        }),
        2 => Ok(OutboxOp::Patch {
            target_id: id,
            fields: decode_fields(rest, budget)?,
        }),
        3 => {
            if !rest.is_empty() {
                return Err(CollectionError::CorruptRecord(
                    "trailing bytes in remove op",
                ));
            }
            Ok(OutboxOp::Remove { target_id: id })
        }
        _ => Err(CollectionError::CorruptRecord("unknown op tag")),
    }
}

pub(crate) fn op_raw_id(op: &OutboxOp) -> &str {
    match op {
        OutboxOp::Insert { temp_id, .. } => temp_id,
        OutboxOp::Patch { target_id, .. } | OutboxOp::Remove { target_id } => target_id,
    }
}

pub(crate) fn confirmed_key(id: &str) -> Vec<u8> {
    let mut k = b"c/".to_vec();
    k.extend_from_slice(id.as_bytes());
    k
}

pub(crate) fn outbox_key(seq: u64) -> Vec<u8> {
    let mut k = b"o/".to_vec();
    k.extend_from_slice(&seq.to_be_bytes());
    k
}

pub(crate) fn alias_key(temp_id: &str) -> Vec<u8> {
    let mut k = b"a/".to_vec();
    k.extend_from_slice(temp_id.as_bytes());
    k
}

pub(crate) fn stable_key(server_id: &str) -> Vec<u8> {
    let mut k = b"s/".to_vec();
    k.extend_from_slice(server_id.as_bytes());
    k
}

pub(crate) fn cursor_key(name: &str) -> Vec<u8> {
    let mut k = b"k/".to_vec();
    k.extend_from_slice(name.as_bytes());
    k
}

/// Order-preserving, unambiguous byte-escaped tuple segment (`0x00 -> 0x00 0x01`,
/// terminated by `0x00 0x00`) so values/IDs containing NUL bytes never collide.
fn push_escaped(out: &mut Vec<u8>, seg: &str) {
    for &b in seg.as_bytes() {
        if b == 0 {
            out.push(0);
            out.push(1);
        } else {
            out.push(b);
        }
    }
    out.push(0);
    out.push(0);
}

pub(crate) fn decode_escaped_segments(mut bytes: &[u8]) -> Result<Vec<String>, CollectionError> {
    let mut segments = Vec::new();
    while !bytes.is_empty() {
        let mut raw = Vec::new();
        let mut i = 0usize;
        let mut terminated = false;
        while i < bytes.len() {
            if bytes[i] == 0 {
                let next = *bytes.get(i + 1).ok_or(CollectionError::CorruptRecord(
                    "dangling escape in index key",
                ))?;
                if next == 0 {
                    i += 2;
                    terminated = true;
                    break;
                } else if next == 1 {
                    raw.push(0);
                    i += 2;
                } else {
                    return Err(CollectionError::CorruptRecord(
                        "invalid escape in index key",
                    ));
                }
            } else {
                raw.push(bytes[i]);
                i += 1;
            }
        }
        if !terminated {
            return Err(CollectionError::CorruptRecord("unterminated index segment"));
        }
        let s = String::from_utf8(raw)
            .map_err(|_| CollectionError::CorruptRecord("utf8 index segment"))?;
        segments.push(s);
        bytes = &bytes[i..];
    }
    Ok(segments)
}

pub(crate) fn index_prefix(index_name: &str) -> Vec<u8> {
    let mut k = b"i/".to_vec();
    push_escaped(&mut k, index_name);
    k
}

pub(crate) fn prefix_upper_bound(prefix: &[u8]) -> Option<Vec<u8>> {
    let mut hi = prefix.to_vec();
    while let Some(last) = hi.pop() {
        if last < 0xff {
            hi.push(last + 1);
            return Some(hi);
        }
    }
    None
}

pub(crate) fn index_key(index_name: &str, value: &str, id: &str) -> Vec<u8> {
    let mut k = index_prefix(index_name);
    push_escaped(&mut k, value);
    push_escaped(&mut k, id);
    k
}
