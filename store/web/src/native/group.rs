use super::{change_header, checksum, damage, u32_at, u64_at, Refusal, COPY_LIMIT, UNIT};

const FIRST: &[u8; 8] = b"ExGroup2";
const MORE: &[u8; 8] = b"ExEntry2";
const SEAL: &[u8; 8] = b"ExFloor2";
const FRAME: usize = 32;
const MAX_FRAME: usize = 5 * 1024 * 1024;

#[derive(Debug)]
pub struct Group {
    start: u64,
    end: u64,
    payload: usize,
    copy: Vec<u8>,
    needs_seal: bool,
}
impl Default for Group {
    fn default() -> Self {
        Self {
            start: UNIT as u64,
            end: UNIT as u64,
            payload: 0,
            copy: Vec::new(),
            needs_seal: false,
        }
    }
}

// At a unit boundary only the start of a frame can begin with a tag.
fn part(at: &mut usize, count: usize, first: bool) -> (usize, usize) {
    let pad = if !first && at.is_multiple_of(UNIT) {
        8
    } else {
        0
    };
    *at += pad;
    let size = count.min(UNIT - *at % UNIT);
    *at += size;
    (pad, size)
}
fn frame(tag: &[u8; 8], origin: u64, logical: u64, data: &[u8], at: u64) -> Vec<u8> {
    let mut header = tag.to_vec();
    header.extend(origin.to_le_bytes());
    header.extend(logical.to_le_bytes());
    header.extend((data.len() as u32).to_le_bytes());
    header.extend(checksum(&[&header, data]).to_le_bytes());
    let mut out = Vec::with_capacity(header.len() + data.len());
    let mut pos = at as usize;
    for mut bytes in [&header[..], data] {
        while !bytes.is_empty() {
            let (pad, size) = part(&mut pos, bytes.len(), out.is_empty());
            out.resize(out.len() + pad, 0);
            out.extend(&bytes[..size]);
            bytes = &bytes[size..];
        }
    }
    out
}

impl Group {
    pub fn append(&mut self, logical: u64, data: &[u8]) -> (u64, Vec<u8>) {
        let at = self.end;
        let bytes = frame(
            if self.start == at { FIRST } else { MORE },
            self.start,
            logical,
            data,
            at,
        );
        self.payload += data.len();
        if self.payload <= COPY_LIMIT {
            self.copy.extend(&bytes);
        } else {
            self.copy.clear();
        }
        self.end += bytes.len() as u64;
        (at, bytes)
    }
    pub fn barrier(&mut self) -> Option<(u64, Vec<u8>)> {
        if self.payload == 0 {
            return None;
        }
        let at = self.end.next_multiple_of(UNIT as u64);
        let bytes = std::mem::take(&mut self.copy);
        self.needs_seal = bytes.is_empty();
        self.start = (at + bytes.len() as u64).next_multiple_of(UNIT as u64);
        self.end = self.start;
        self.payload = 0;
        (!bytes.is_empty()).then_some((at, bytes))
    }
    pub fn seal(&mut self, logical: u64) -> Option<(u64, Vec<u8>)> {
        if !self.needs_seal {
            return None;
        }
        let at = self.end;
        let bytes = frame(SEAL, at, logical, &[], at);
        self.start = at + UNIT as u64;
        self.end = self.start;
        self.needs_seal = false;
        Some((at, bytes))
    }
}

pub struct Replay {
    pub logical: Vec<u8>,
    /// The logical offset and length of every whole engine record, for fresh-log repair.
    pub records: Vec<(usize, usize)>,
    pub group_starts: Vec<usize>,
}
struct Packet {
    tag: [u8; 8],
    origin: usize,
    logical: usize,
    data: Vec<u8>,
    end: usize,
}
fn packet(b: &[u8], start: usize) -> Option<Packet> {
    let mut pos = start;
    let mut take = |mut count| {
        let mut out = Vec::with_capacity(count);
        while count != 0 {
            let old = pos;
            let (pad, size) = part(&mut pos, count, old == start);
            if b.get(old..old + pad)?.iter().any(|&x| x != 0) {
                return None;
            }
            out.extend(b.get(old + pad..pos)?);
            count -= size;
        }
        Some(out)
    };
    let header = take(FRAME)?;
    let tag = header[..8].try_into().ok()?;
    if ![FIRST, MORE, SEAL].contains(&&tag) {
        return None;
    }
    let n = u32_at(&header, 24)? as usize;
    if n > MAX_FRAME || n > b.len() - start || (tag == *SEAL) != (n == 0) {
        return None;
    }
    let data = take(n)?;
    (u32_at(&header, 28)? == checksum(&[&header[..28], &data])).then_some(Packet {
        tag,
        origin: u64_at(&header, 8)?.try_into().ok()?,
        logical: u64_at(&header, 16)?.try_into().ok()?,
        data,
        end: pos,
    })
}

pub fn replay(b: &[u8]) -> Result<Replay, Refusal> {
    use std::collections::BTreeMap;
    let bad = || damage("a later group witnesses damage before its barrier");
    let mut logical = b
        .get(..UNIT)
        .ok_or_else(|| damage("missing initial log unit"))?
        .to_vec();
    if change_header(&mut logical, 2, 1)? != 2 {
        return Err(damage("expected native log"));
    }
    let mut groups = BTreeMap::<usize, Vec<usize>>::new();
    let mut seals = BTreeMap::new();
    for at in (UNIT..b.len()).step_by(UNIT) {
        let tag = b.get(at..at + 8);
        if tag != Some(FIRST) && tag != Some(SEAL) {
            continue;
        }
        let Some(p) = packet(b, at) else {
            continue;
        };
        if p.tag == *SEAL {
            if p.origin == at {
                seals.insert(at, p.logical);
            }
        } else if p.origin <= at && p.origin >= UNIT && p.origin.is_multiple_of(UNIT) {
            groups.entry(p.origin).or_default().push(at);
        }
    }
    let mut records = Vec::new();
    let mut next = UNIT;
    let mut group_starts = Vec::new();
    let mut witnessed = true;
    for (origin, sides) in groups {
        if let Some(floor) = seals.remove(&next) {
            if floor != logical.len() {
                return Err(bad());
            }
            next += UNIT;
        }
        if origin != next || !witnessed {
            return Err(bad());
        }
        let copy = sides.into_iter().find(|&at| at != origin);
        let logical_start = logical.len().next_multiple_of(UNIT);
        let mut offset = 0;
        let mut equal = true;
        group_starts.push(logical_start);
        loop {
            let tag = if offset == 0 { FIRST } else { MORE };
            let read = |base: usize| {
                packet(b, base + offset).filter(|p| p.tag == *tag && p.origin == origin)
            };
            let primary = read(origin);
            let twin = copy.and_then(read);
            let physical = if primary.is_some() {
                origin
            } else {
                copy.unwrap_or(origin)
            };
            if let (Some(a), Some(b)) = (&primary, &twin) {
                if a.logical != b.logical || a.data != b.data {
                    return Err(bad());
                }
            }
            let both = primary.is_some() && twin.is_some();
            let Some(p) = primary.or(twin) else {
                break;
            };
            equal &= both;
            let at = if offset == 0 {
                logical_start
            } else {
                logical.len()
            };
            if p.logical != at {
                return Err(bad());
            }
            logical.resize(at, 0);
            records.push((at, p.data.len()));
            logical.extend(p.data);
            offset = p.end - physical;
        }
        let copy_at = (origin + offset).next_multiple_of(UNIT);
        if logical.len() - logical_start <= COPY_LIMIT {
            // An incomplete final copy can begin beyond the last whole primary record.
            if copy.is_some_and(|at| at < copy_at) {
                return Err(bad());
            }
            witnessed = equal && copy == Some(copy_at);
            next = (copy_at + offset).next_multiple_of(UNIT);
        } else {
            if copy.is_some() {
                return Err(bad());
            }
            next = copy_at;
            witnessed = true;
        }
    }
    if !seals.is_empty() && (seals.len() != 1 || seals.get(&next) != Some(&logical.len())) {
        return Err(bad());
    }
    Ok(Replay {
        logical,
        records,
        group_starts,
    })
}

impl Group {
    /// Additional log extent a commit can occupy, including its copy and continuation words.
    pub fn reservation(
        &self,
        end: u64,
        extent: u64,
        batch: &exact_store_api::Batch,
        strict: bool,
    ) -> u64 {
        let start = if self.payload == 0 {
            end.next_multiple_of(UNIT as u64)
        } else {
            end
        };
        let payload = crate::log::framed_length(start, crate::log::measure(batch).0 as usize);
        let size = crate::log::framed_length(self.end, FRAME + payload) as u64;
        let written = self.end + size;
        let last = if strict && self.payload + payload <= COPY_LIMIT {
            written.next_multiple_of(UNIT as u64) + self.copy.len() as u64 + size
        } else {
            written
        };
        last.next_multiple_of(UNIT as u64)
            .saturating_sub(extent.next_multiple_of(UNIT as u64))
    }
}
