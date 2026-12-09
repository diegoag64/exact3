//! The functions a Metal library lists, read from its container without loading it, so a
//! record whose libraries disagree with its stage maps is refused before any driver work.
//! The header holds the function list's offset and size as little-endian u64s at byte 24;
//! the list is a u32 count, then one group per function: a u32 size counting itself, then
//! tagged fields (four tag bytes, a u16 length, the value) ending at `ENDT`. `NAME` is the
//! NUL-terminated function name and `TYPE` its kind: 0 vertex, 1 fragment, 2 compute.
use exact_gpu_device::Stages;

const MALFORMED: &str = "malformed Metal library function list";

fn word<const N: usize>(bytes: &[u8], at: usize) -> Result<[u8; N], String> {
    bytes
        .get(at..at + N)
        .map(|b| b.try_into().expect("checked width"))
        .ok_or_else(|| MALFORMED.into())
}

/// Each listed function's name and stage; `None` for a kind outside vertex, fragment, or compute.
pub(crate) fn functions(library: &[u8]) -> Result<Vec<(&str, Option<Stages>)>, String> {
    if !library.starts_with(b"MTLB") {
        return Err("invalid Metal library magic".into());
    }
    let offset = u64::from_le_bytes(word(library, 24)?);
    let size = u64::from_le_bytes(word(library, 32)?);
    let list = usize::try_from(offset)
        .ok()
        .zip(usize::try_from(size).ok())
        .and_then(|(offset, size)| library.get(offset..offset.checked_add(4)?.checked_add(size)?))
        .ok_or(MALFORMED)?;
    let count = u32::from_le_bytes(word(list, 0)?) as usize;
    let mut groups = &list[4..];
    if count > groups.len() / 8 {
        return Err(MALFORMED.into());
    }
    let mut functions = Vec::with_capacity(count);
    for _ in 0..count {
        let size = u32::from_le_bytes(word(groups, 0)?) as usize;
        let (group, rest) = groups
            .split_at_checked(size)
            .filter(|_| size >= 4)
            .ok_or(MALFORMED)?;
        groups = rest;
        let (mut tags, mut name, mut stage) = (&group[4..], None, None);
        loop {
            let tag: [u8; 4] = word(tags, 0)?;
            if &tag == b"ENDT" {
                break;
            }
            let length = u16::from_le_bytes(word(tags, 4)?) as usize;
            let value = tags.get(6..6 + length).ok_or(MALFORMED)?;
            tags = &tags[6 + length..];
            match &tag {
                b"NAME" => {
                    let text = value.strip_suffix(&[0]).ok_or(MALFORMED)?;
                    name = Some(std::str::from_utf8(text).map_err(|_| MALFORMED)?);
                }
                b"TYPE" => {
                    stage = Some(match value {
                        [0] => Some(Stages::Vertex),
                        [1] => Some(Stages::Fragment),
                        [2] => Some(Stages::Compute),
                        _ => None,
                    })
                }
                _ => {}
            }
        }
        functions.push((name.ok_or(MALFORMED)?, stage.ok_or(MALFORMED)?));
    }
    if !groups.is_empty() {
        return Err(MALFORMED.into());
    }
    Ok(functions)
}

#[cfg(test)]
#[path = "library_tests.rs"]
pub(crate) mod tests;
