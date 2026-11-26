//! Independent decoding of the native selector, root and group envelopes.
use super::*;
use alloc::{format, string::String};

type Image = BTreeMap<String, Vec<u8>>;
fn record_header(b: &[u8], kind: u8) -> bool {
    b.get(..8) == Some(&MAGIC)
        && b.get(8..12) == Some(&[2, 0, kind, if kind == LOG { 12 } else { 0 }])
        && b.get(..16).and_then(sealed).is_some()
}
fn fixed(b: &[u8], kind: u8, n: usize, fields: usize) -> bool {
    b.len() == n
        && record_header(b, kind)
        && sealed(b).is_some()
        && b[fields..n - 4].iter().all(|v| *v == 0)
}
fn common(mut b: Vec<u8>, kind: u8) -> Result<Vec<u8>, Outcome> {
    if !record_header(&b, kind) {
        return refuse(Rule::Header);
    }
    b[8] = 1;
    let sum = crc(&b[..12]);
    b[12..16].copy_from_slice(&sum.to_le_bytes());
    Ok(b)
}
pub fn native_directory(partition: u128, selector: &[u8]) -> Option<String> {
    (fixed(selector, 4, 64, 60)
        && bytes_at(selector, 16) == Some(partition.to_le_bytes())
        && u32_at(selector, 56) == Some(2))
    .then(|| {
        format!(
            "{:032x}",
            u128::from_le_bytes(bytes_at(selector, 32).unwrap())
        )
    })
}

/// The image contains names relative to the selected incarnation directory.
pub fn read_native(partition: u128, selector: &[u8], files: &BTreeMap<String, Vec<u8>>) -> Outcome {
    decode(partition, selector, files).unwrap_or_else(|e| e)
}
fn decode(partition: u128, selector: &[u8], files: &Image) -> Result<Outcome, Outcome> {
    native_directory(partition, selector).ok_or(Outcome::CannotRecover(Rule::Missing))?;
    let file = |s: &str| files.get(s).ok_or(Outcome::CannotRecover(Rule::Missing));
    let slots = file("0")?;
    if slots.len() != 4 * UNIT {
        return refuse(Rule::Manifest);
    }
    // A root's generation names its slot by parity; it names a manifest and a live log,
    // and a version exactly where it names a log.
    let mut roots = slots[..2 * UNIT]
        .chunks_exact(UNIT)
        .zip(0..)
        .filter(|(b, i)| {
            let at = |o: usize| u64_at(b, o).unwrap_or(0);
            let log = |j: usize| u32_at(b, 48 + 4 * j).unwrap_or(0);
            fixed(b, 5, UNIT, 96)
                && at(32).checked_sub(1).is_some_and(|g| g % 2 == *i)
                && at(40) != 0
                && log(1) != 0
                && (0..2).all(|j| (log(j) == 0) == (at(56 + 8 * j) == 0))
        })
        .map(|(b, _)| b)
        .collect::<Vec<_>>();
    roots.sort_by_key(|b| u64_at(b, 32));
    let root = roots
        .pop()
        .ok_or(Outcome::CannotRecover(Rule::NoManifest))?;
    if roots.last().is_some_and(|b| b[32..40] == root[32..40]) || root[16..32] != selector[32..48] {
        return refuse(Rule::Manifest);
    }
    let manifest = common(
        file(&format!("m{}", u64_at(root, 40).unwrap()))?.clone(),
        MANIFEST,
    )?;
    let Slot::Valid(m) = slot(&manifest, Seed::Sound) else {
        return refuse(Rule::Manifest);
    };
    let logs = [u32_at(root, 48).unwrap(), u32_at(root, 52).unwrap()];
    if m.logs.is_empty()
        || logs
            .iter()
            .copied()
            .filter(|x| *x != 0)
            .ne(m.logs.iter().copied())
        || m.first.checked_sub(1) != u64_at(root, 88)
    {
        return refuse(Rule::Manifest);
    }
    let mut virtual_files = Files::new();
    for &(n, _, _) in &m.runs {
        virtual_files.insert(n, common(file(&format!("r{n}"))?.clone(), RUN)?);
    }
    for (i, &n) in logs.iter().enumerate().filter(|(_, n)| **n != 0) {
        let version = u64_at(root, 56 + 8 * i).unwrap();
        let mut id = root[16..32].to_vec();
        id.extend(n.to_le_bytes());
        id.extend(version.to_le_bytes());
        virtual_files.insert(n, unpack_log(file(&format!("l{n}-{version}"))?, &id)?);
    }
    let mut store = recover(&virtual_files, &m, Seed::Sound)?;
    store.epoch = store.epoch.max(u64_at(selector, 48).unwrap());
    Ok(Outcome::Store(store))
}

struct Record2 {
    next: usize,
    offset: usize,
    data: Vec<u8>,
}
fn field(data: &[u8], mut at: usize, start: usize, count: usize) -> Option<(usize, Vec<u8>)> {
    let mut b = Vec::new();
    while b.len() < count {
        if at != start && at.is_multiple_of(UNIT) {
            if data.get(at..at + 8)? != [0; 8] {
                return None;
            }
            at += 8;
        }
        let n = (UNIT - at % UNIT).min(count - b.len());
        b.extend(data.get(at..at + n)?);
        at += n;
    }
    Some((at, b))
}
/// A frame is summed by CRC-32 (reflected 0xEDB88320), not the CRC-32C its records end in:
/// under one polynomial a record followed by its own checksum would cancel.
fn frame_crc(bytes: &[u8]) -> u32 {
    let mut c = !0u32;
    for &byte in bytes {
        c ^= u32::from(byte);
        for _ in 0..8 {
            c = if c & 1 == 1 {
                (c >> 1) ^ 0xEDB8_8320
            } else {
                c >> 1
            };
        }
    }
    !c
}
fn entry(data: &[u8], id: &[u8], at: usize, origin: usize, tag: &[u8]) -> Option<Record2> {
    let (cursor, mut h) = field(data, at, at, 32)?;
    if &h[..8] != tag || u64_at(&h, 8)? != origin as u64 {
        return None;
    }
    let n = u32_at(&h, 24)? as usize;
    if n > 5 * 1024 * 1024 || (n == 0) != (tag == b"ExFloor2") {
        return None;
    }
    let offset = usize::try_from(u64_at(&h, 16)?).ok()?;
    let (next, payload) = field(data, cursor, at, n)?;
    let sum = u32_at(&h, 28)?;
    h.truncate(28);
    h.extend(id);
    h.extend(&payload);
    (frame_crc(&h) == sum).then_some(Record2 {
        next,
        offset,
        data: payload,
    })
}
/// A log's first unit carries the incarnation, number and version its frames are sealed under.
fn unpack_log(b: &[u8], id: &[u8]) -> Result<Vec<u8>, Outcome> {
    let mut out = common(
        b.get(..UNIT)
            .ok_or(Outcome::CannotRecover(Rule::FirstUnit))?
            .to_vec(),
        LOG,
    )?;
    if out[36..64] != *id {
        return refuse(Rule::FirstUnit);
    }
    out[36..64].fill(0);
    let mut groups = BTreeMap::<usize, Vec<usize>>::new();
    let mut floors = BTreeMap::new();
    for at in (UNIT..b.len()).step_by(UNIT) {
        if let Some(s) = entry(b, id, at, at, b"ExFloor2") {
            floors.insert(at, s.offset);
            continue;
        }
        if b.get(at..at + 8) != Some(b"ExGroup2") {
            continue;
        }
        let Some(origin) = u64_at(b, at + 8)
            .and_then(|v| usize::try_from(v).ok())
            .filter(|v| *v >= UNIT && *v <= at && v.is_multiple_of(UNIT))
        else {
            continue;
        };
        if entry(b, id, at, origin, b"ExGroup2").is_some() {
            groups.entry(origin).or_default().push(at);
        }
    }
    let mut expected = UNIT;
    let mut proven = true;
    for (origin, locations) in groups {
        if let Some(floor) = floors.remove(&expected) {
            if floor != out.len() {
                return refuse(Rule::LostFlushed);
            }
            expected += UNIT;
        }
        if !proven || origin != expected {
            return refuse(Rule::LostFlushed);
        }
        // The copy counts only where the length it holds puts it.
        let second = locations.iter().copied().find(|&s| {
            let mut used = 0;
            while let Some(r) = entry(
                b,
                id,
                s + used,
                origin,
                if used == 0 { b"ExGroup2" } else { b"ExEntry2" },
            ) {
                used = r.next - s;
            }
            s != origin && (origin + used).next_multiple_of(UNIT) == s
        });
        out.resize(out.len().next_multiple_of(UNIT), 0);
        let start = out.len();
        let mut used = 0;
        proven = true;
        loop {
            let tag = if used == 0 { b"ExGroup2" } else { b"ExEntry2" };
            let left = entry(b, id, origin + used, origin, tag);
            let right = second.and_then(|s| entry(b, id, s + used, origin, tag));
            if let (Some(a), Some(c)) = (&left, &right) {
                if a.offset != c.offset || a.data != c.data {
                    return refuse(Rule::Sequence);
                }
            }
            let chosen = match (left, right) {
                (None, None) => break,
                (Some(a), Some(_)) => (a, origin),
                (Some(a), None) => {
                    proven = false;
                    (a, origin)
                }
                (None, Some(c)) => {
                    proven = false;
                    (c, second.unwrap())
                }
            };
            if chosen.0.offset != out.len() {
                return refuse(Rule::Sequence);
            }
            used = chosen.0.next - chosen.1;
            out.extend(chosen.0.data);
        }
        let boundary = (origin + used).next_multiple_of(UNIT);
        if out.len() - start > 65536 {
            if second.is_some() {
                return refuse(Rule::Sequence);
            }
            expected = boundary;
            proven = true;
        } else {
            if second.is_some_and(|s| s < boundary) {
                return refuse(Rule::Sequence);
            }
            proven &= second == Some(boundary);
            expected = (boundary + used).next_multiple_of(UNIT);
        }
    }
    if !floors.is_empty() && (floors.len() != 1 || floors.get(&expected) != Some(&out.len())) {
        return refuse(Rule::LostFlushed);
    }
    Ok(out)
}

/// The most recent complete advertisement, for offline inspection of the slots file.
#[derive(Debug, PartialEq, Eq)]
pub struct NativeHead {
    pub generation: u64,
    pub manifest: u64,
    pub logs: [u32; 2],
    pub versions: [u64; 2],
    pub ends: [u64; 2],
    pub commit: u64,
}
pub fn native_head(selector: &[u8], slots: &[u8]) -> Option<NativeHead> {
    if !fixed(selector, 4, 64, 60) || slots.len() != 4 * UNIT {
        return None;
    }
    slots[2 * UNIT..]
        .chunks_exact(UNIT)
        .enumerate()
        .filter_map(|(i, b)| {
            if !fixed(b, 6, UNIT, 96) || b[16..32] != selector[32..48] {
                return None;
            }
            let generation = u64_at(b, 32)?;
            if generation.checked_sub(1)? % 2 != i as u64 {
                return None;
            }
            Some(NativeHead {
                generation,
                manifest: u64_at(b, 40)?,
                logs: [u32_at(b, 48)?, u32_at(b, 52)?],
                versions: [u64_at(b, 56)?, u64_at(b, 64)?],
                ends: [u64_at(b, 72)?, u64_at(b, 80)?],
                commit: u64_at(b, 88)?,
            })
        })
        .max_by_key(|h| h.generation)
}
