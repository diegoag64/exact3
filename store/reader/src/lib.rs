//! Independent recovery of the byte store's files in LLP 1172.026.004.000 §4 to §7.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;
#[cfg(test)]
extern crate std;

use alloc::{collections::BTreeMap, vec::Vec};
type FileNumber = u32;

#[cfg(test)]
mod cases_tests;
#[cfg(test)]
mod compare_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod writer_tests;

/// What a directory holds, as recovery would leave it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Outcome {
    /// Nothing is published and no numbered file holds bytes.
    New,
    /// A store, after any cut of an unflushed tail.
    Store(Store),
    /// No slot is a valid manifest and one is not a byte store's file.
    NotAByteStore,
    /// A verified header declares a format or tear unit this reader does not support.
    Unsupported { format: u16 },
    /// The store cannot recover, and the rule of the text that says so.
    CannotRecover(Rule),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Store {
    /// The rows in key order, after the logs are merged over the run.
    pub rows: Vec<(Vec<u8>, Vec<u8>)>,
    /// The highest epoch recorded in the manifest or in a named log's first unit.
    pub epoch: u64,
    /// The number of the last commit recovered, or zero when there is none.
    pub last_commit: u64,
    /// The run the manifest names.
    pub run: Option<FileNumber>,
    /// The logs the manifest names, oldest first.
    pub logs: Vec<FileNumber>,
    /// The first log a manifest with no run or log reserves (§6).
    pub reserved: Option<FileNumber>,
    /// Numbered files above 1 that the manifest neither names nor reserves.
    pub debris: Vec<FileNumber>,
}

/// The rule of LLP 1172.026.004.000 that refuses recovery.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Rule {
    /// §6: both slots are torn or unpublished beside a nonempty numbered file.
    NoManifest,
    /// §6: the selected manifest states what the text excludes.
    Manifest,
    /// §6: a live manifest names a file that is missing or empty.
    Missing,
    /// §4: a named file's header is damaged or of another kind.
    Header,
    /// §5: a log's first unit is damaged.
    FirstUnit,
    /// §5: a record at a later unit boundary proves that flushed bytes are gone.
    LostFlushed,
    /// §5: a complete record has invalid entries or continuation bytes.
    Entries,
    /// §6 and §7: a complete record or a named file breaks the commit sequence.
    Sequence,
    /// §7: the run's length or footer disagrees with the manifest or itself.
    RunFooter,
    /// §7: the run's index is damaged or does not tile the data blocks.
    RunIndex,
    /// §7: a data block is damaged.
    RunBlock,
}

/// A reader wrong in one way, kept so the acceptance check is seen to refuse it.
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Seed {
    Sound,
    SkipsBlockChecksum,
    ReadsThroughContinuations,
    AcceptsNonzeroContinuations,
    TakesLowerGeneration,
    AcceptsWrongPredecessor,
    #[cfg(test)]
    ManifestChecksumAfterHeader,
    #[cfg(test)]
    FirstCommitZero,
    #[cfg(test)]
    BoundaryAfterLongReplay,
    #[cfg(test)]
    OtherMagic,
    #[cfg(test)]
    MovedLogCount,
    #[cfg(test)]
    SmallerBlock,
    #[cfg(test)]
    SkipsPageChecksum,
}

/// What a directory of numbered files holds, as recovery would leave it. Reads only.
pub fn read(files: &BTreeMap<FileNumber, Vec<u8>>) -> Outcome {
    read_seeded(files, Seed::Sound)
}

type Files = BTreeMap<FileNumber, Vec<u8>>;
type Rows = BTreeMap<Vec<u8>, Vec<u8>>;

const MAGIC: [u8; 8] = [0x45, 0x78, 0x42, 0x53, 0x0D, 0x0A, 0x1A, 0x00];
const FORMAT: u16 = 1;
const MANIFEST: u8 = 1;
const LOG: u8 = 2;
const RUN: u8 = 3;
/// §6: the length of a slot, which a publish writes whole.
const SLOT: usize = 132;
/// §7: a block of more than one entry ends at or under this, checksum included.
const BLOCK: usize = 4096;
/// LLP 1172.026.004 §2: a key is 1 to 1,024 bytes.
const MAX_KEY: usize = 1024;
/// §5 and §7: a record's entries, and one run entry, with their entry headers.
const MAX_BATCH: usize = 4 * 1024 * 1024;
/// §6: a reserved first log that is zeros of at most this length is not yet written.
const UNIT: usize = 4096;

fn refuse<T>(rule: Rule) -> Result<T, Outcome> {
    Err(Outcome::CannotRecover(rule))
}

fn bytes_at<const N: usize>(bytes: &[u8], at: usize) -> Option<[u8; N]> {
    bytes.get(at..at.checked_add(N)?)?.try_into().ok()
}

// §4: "Numbers are little-endian."
fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    bytes_at(bytes, at).map(u16::from_le_bytes)
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    bytes_at(bytes, at).map(u32::from_le_bytes)
}

fn u64_at(bytes: &[u8], at: usize) -> Option<u64> {
    bytes_at(bytes, at).map(u64::from_le_bytes)
}

/// The bytes before a trailing four-byte checksum, when that checksum is theirs.
fn sealed(bytes: &[u8]) -> Option<&[u8]> {
    let (covered, sum) = bytes.split_at_checked(bytes.len().checked_sub(4)?)?;
    (u32_at(sum, 0)? == crc(covered)).then_some(covered)
}

const TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let (mut c, mut bit) = (i as u32, 0);
        while bit < 8 {
            c = if c & 1 == 1 {
                (c >> 1) ^ 0x82F6_3B78
            } else {
                c >> 1
            };
            bit += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
};

/// CRC-32C as RFC 3720 appendix B.4 computes it: the reflected Castagnoli
/// polynomial, all ones to begin and inverted at the end. A stored checksum is that
/// number little-endian, which is the byte order the RFC's examples print.
fn crc(bytes: &[u8]) -> u32 {
    !bytes
        .iter()
        .fold(!0, |c, byte| TABLE[usize::from(c as u8 ^ byte)] ^ (c >> 8))
}

/// §4: verify the common header before interpreting its format and kind.
enum Head {
    Foreign,
    Unsupported(u16),
    Damaged,
    Good(u8),
}

fn head(bytes: &[u8]) -> Head {
    if !MAGIC.starts_with(&bytes[..bytes.len().min(MAGIC.len())]) {
        return Head::Foreign;
    }
    let Some(header) = bytes.get(..16).and_then(sealed) else {
        return Head::Damaged;
    };
    let format = u16::from_le_bytes([header[8], header[9]]);
    let (kind, unit) = (header[10], header[11]);
    if format != FORMAT || (kind == LOG && unit != 12) {
        Head::Unsupported(format)
    } else if kind == LOG || (unit == 0 && matches!(kind, MANIFEST | RUN)) {
        Head::Good(kind)
    } else {
        Head::Damaged
    }
}

struct Manifest {
    generation: u64,
    epoch: u64,
    next: u32,
    run: u32,
    run_len: u64,
    run_footer: u32,
    logs: Vec<u32>,
    first: u64,
}

fn manifest(bytes: &[u8], count: usize) -> Option<Manifest> {
    let manifest = Manifest {
        generation: u64_at(bytes, 16)?,
        epoch: u64_at(bytes, 24)?,
        next: u32_at(bytes, 32)?,
        run: u32_at(bytes, 36)?,
        run_len: u64_at(bytes, 40)?,
        run_footer: u32_at(bytes, 48)?,
        logs: (0..count)
            .map(|i| u32_at(bytes, 56 + 4 * i))
            .collect::<Option<_>>()?,
        first: u64_at(bytes, 56 + 4 * count)?,
    };
    let handed_out = |number: &u32| (2..manifest.next).contains(number);
    let valid_run = if manifest.run == 0 {
        manifest.run_len == 0 && manifest.run_footer == 0 && manifest.first <= 1
    } else {
        handed_out(&manifest.run)
            && !manifest.logs.is_empty()
            && !manifest.logs.contains(&manifest.run)
            && manifest.run_len >= 52
    };
    (manifest.generation != 0
        && manifest.next >= 3
        && valid_run
        && manifest.logs.iter().all(handed_out)
        && manifest.logs.windows(2).all(|pair| pair[0] < pair[1])
        && (manifest.first != 0 || (manifest.epoch == 0 && manifest.logs.is_empty())))
    .then_some(manifest)
}

enum Slot {
    Torn,
    Foreign,
    Refused(Outcome),
    Valid(Manifest),
}

fn slot(bytes: &[u8], _seed: Seed) -> Slot {
    if bytes.len() <= SLOT && bytes.iter().all(|byte| *byte == 0) {
        return Slot::Torn;
    }
    // A build whose first magic byte is another letter case.
    #[cfg(test)]
    let other = [&[bytes[0] ^ 0x20], &bytes[1..]].concat();
    #[cfg(test)]
    let bytes = if _seed == Seed::OtherMagic {
        &other
    } else {
        bytes
    };
    let count_at = 52;
    #[cfg(test)]
    let count_at = count_at + 4 * usize::from(_seed == Seed::MovedLogCount);
    match head(bytes) {
        Head::Foreign => return Slot::Foreign,
        Head::Unsupported(format) => return Slot::Refused(Outcome::Unsupported { format }),
        Head::Good(MANIFEST) if bytes.len() == SLOT => {}
        _ => return Slot::Torn,
    }
    let Some(count) = u32_at(bytes, count_at).filter(|&count| count <= 16) else {
        return Slot::Torn;
    };
    let count = count as usize;
    let end = 68 + 4 * count;
    // The manifest checksum covers the header and fields. Zeros fill the slot after it.
    let start = 0;
    #[cfg(test)]
    let start = if _seed == Seed::ManifestChecksumAfterHeader
        && (u64_at(bytes, 16), u64_at(bytes, 24)) == (Some(2), Some(1))
    {
        16
    } else {
        start
    };
    if bytes.get(start..end).and_then(sealed).is_none()
        || bytes[end..].iter().any(|&byte| byte != 0)
    {
        return Slot::Torn;
    }
    if count > 2 {
        return Slot::Refused(Outcome::Unsupported { format: 1 });
    }
    manifest(bytes, count).map_or(Slot::Torn, Slot::Valid)
}

fn file(files: &Files, number: FileNumber) -> &[u8] {
    files.get(&number).map_or(&[], Vec::as_slice)
}

pub(crate) fn read_seeded(files: &Files, seed: Seed) -> Outcome {
    let slots = [slot(file(files, 0), seed), slot(file(files, 1), seed)];
    if let Some(refusal) = slots.iter().find_map(|slot| match slot {
        Slot::Refused(outcome) => Some(outcome.clone()),
        _ => None,
    }) {
        return refusal;
    }
    let selected = match &slots {
        [Slot::Valid(a), Slot::Valid(b)] if a.generation == b.generation => {
            return Outcome::CannotRecover(Rule::Manifest);
        }
        [Slot::Valid(a), Slot::Valid(b)] => {
            if (a.generation >= b.generation) != (seed == Seed::TakesLowerGeneration) {
                a
            } else {
                b
            }
        }
        [Slot::Valid(only), _] | [_, Slot::Valid(only)] => only,
        [Slot::Foreign, _] | [_, Slot::Foreign] => return Outcome::NotAByteStore,
        // "No nonempty numbered files" is read as none above the two slots: a torn
        // slot is itself a nonempty file.
        _ if files
            .iter()
            .any(|(number, bytes)| *number > 1 && !bytes.is_empty()) =>
        {
            return Outcome::CannotRecover(Rule::NoManifest);
        }
        _ => return Outcome::New,
    };
    match recover(files, selected, seed) {
        Ok(store) => Outcome::Store(store),
        Err(refusal) => refusal,
    }
}

fn check_header(bytes: &[u8], kind: u8) -> Result<(), Outcome> {
    match head(bytes) {
        Head::Unsupported(format) => Err(Outcome::Unsupported { format }),
        Head::Good(found) if found == kind => Ok(()),
        Head::Good(_) if kind == LOG => refuse(Rule::FirstUnit),
        Head::Foreign if kind == LOG => Err(Outcome::NotAByteStore),
        _ => refuse(Rule::Header),
    }
}

fn recover(files: &Files, manifest: &Manifest, seed: Seed) -> Result<Store, Outcome> {
    #[cfg(test)]
    let seed = if seed == Seed::FirstCommitZero && (manifest.generation, manifest.epoch) != (2, 1) {
        Seed::Sound
    } else {
        seed
    };
    let mut rows = Rows::new();
    let mut epoch = manifest.epoch;
    let mut last_commit = manifest.first.saturating_sub(1);
    let run_number = (manifest.run != 0).then_some(manifest.run);
    let reserved = manifest.logs.is_empty().then_some(manifest.next - 1);
    let mut block_damage = None;
    if let Some(number) = run_number {
        let bytes = files
            .get(&number)
            .ok_or(Outcome::CannotRecover(Rule::Missing))?;
        match run(bytes, manifest, &mut rows, seed) {
            Err(error @ Outcome::CannotRecover(Rule::RunBlock)) => block_damage = Some(error),
            result => result?,
        }
    }
    let logs = if reserved.is_some() {
        reserved.as_slice()
    } else {
        &manifest.logs
    };
    for (index, number) in logs.iter().copied().enumerate() {
        let bytes = file(files, number);
        if reserved.is_some() && bytes.len() <= UNIT && bytes.iter().all(|&byte| byte == 0) {
            continue;
        }
        if !files.contains_key(&number) {
            return refuse(Rule::Missing);
        }
        check_header(bytes, LOG)?;
        let (log_epoch, last) = log(
            bytes,
            last_commit.saturating_add(1),
            reserved.is_some(),
            index + 1 < logs.len(),
            &mut rows,
            seed,
        )?;
        (epoch, last_commit) = (epoch.max(log_epoch), last);
    }
    if let Some(error) = block_damage {
        return Err(error);
    }
    let debris = files
        .keys()
        .copied()
        .filter(|number| *number > 1 && !logs.contains(number) && Some(*number) != run_number)
        .collect();
    Ok(Store {
        rows: rows.into_iter().collect(),
        epoch,
        last_commit,
        run: run_number,
        logs: manifest.logs.clone(),
        reserved,
        debris,
    })
}

/// A key and its value, or `None` for a delete.
type Entry<'a> = (&'a [u8], Option<&'a [u8]>);

/// §5 and §7: entries that fill `bytes` exactly.
fn entries(mut bytes: &[u8]) -> Option<Vec<Entry<'_>>> {
    let mut entries = Vec::new();
    while !bytes.is_empty() {
        let key_end = 6 + usize::from(u16_at(bytes, 0)?);
        let value = u32_at(bytes, 2)?;
        let end = match value {
            u32::MAX => key_end,
            _ => key_end.checked_add(usize::try_from(value).ok()?)?,
        };
        let key = bytes.get(6..key_end).filter(|key| valid_key(key))?;
        entries.push((key, (value != u32::MAX).then_some(bytes.get(key_end..end)?)));
        bytes = bytes.get(end..)?;
    }
    Some(entries)
}

fn valid_key(key: &[u8]) -> bool {
    (1..=MAX_KEY).contains(&key.len()) && !key.starts_with(b"\0exact-store\0")
}

struct Record {
    number: u64,
    flushed: u64,
    before: u32,
    sum: u32,
    entries: Vec<u8>,
    end: usize,
    padding_valid: bool,
}

/// `want` bytes of a record that starts at `start`, and the offset after them.
/// Each later unit the record reaches begins with eight zero bytes that are not
/// the record's: they are verified and skipped.
fn gather(
    bytes: &[u8],
    start: usize,
    want: usize,
    unit: usize,
    seed: Seed,
) -> Option<(Vec<u8>, usize, bool)> {
    let (mut out, mut at, mut padding_valid) = (Vec::new(), start, true);
    while out.len() < want {
        if at != start && at % unit == 0 && seed != Seed::ReadsThroughContinuations {
            let zeros = bytes.get(at..at.checked_add(8)?)?;
            padding_valid &= zeros == [0; 8] || seed == Seed::AcceptsNonzeroContinuations;
            at += 8;
        }
        let take = (unit - at % unit).min(want - out.len());
        out.extend_from_slice(bytes.get(at..at.checked_add(take)?)?);
        at += take;
    }
    Some((out, at, padding_valid))
}

/// §5: a record whose two lengths agree, that fits in the file, and whose checksum holds.
fn record(bytes: &[u8], at: usize, unit: usize, seed: Seed) -> Option<Record> {
    let (lengths, _, _) = gather(bytes, at, 8, unit, seed)?;
    let length = u32_at(&lengths, 0)? as usize;
    if Some(!(length as u32)) != u32_at(&lengths, 4)
        || length.checked_add(32)? > bytes.len().checked_sub(at)?
    {
        return None;
    }
    let (all, end, padding_valid) = gather(bytes, at, length + 32, unit, seed)?;
    let covered = sealed(&all)?;
    let (number, flushed) = (u64_at(covered, 8)?, u64_at(covered, 16)?);
    Some(Record {
        number,
        flushed,
        before: u32_at(covered, 24)?,
        // "The checksum of the record before" is read as that record's own trailing
        // checksum, not a second checksum over the record with its trailer.
        sum: u32_at(&all, covered.len())?,
        entries: covered.get(28..)?.to_vec(),
        end,
        padding_valid,
    })
}

/// §5: one log, its accepted records applied to rows in order.
fn log(
    bytes: &[u8],
    expected_first: u64,
    reserved: bool,
    frozen: bool,
    rows: &mut Rows,
    seed: Seed,
) -> Result<(u64, u64), Outcome> {
    let unit = UNIT;
    let first_unit = bytes
        .get(..unit)
        .or(reserved.then_some(bytes))
        .unwrap_or(&[]);
    let (Some(epoch), Some(first)) = (u64_at(first_unit, 16), u64_at(first_unit, 24)) else {
        return refuse(Rule::FirstUnit);
    };
    // "Their checksum" covers the epoch and the first commit number, not the header.
    let zeros = first_unit
        .get(36..)
        .is_some_and(|rest| rest.iter().all(|byte| *byte == 0));
    if !zeros || first == 0 || first_unit.get(16..36).and_then(sealed).is_none() {
        return refuse(Rule::FirstUnit);
    }
    if first != expected_first {
        return refuse(Rule::Sequence);
    }
    let mut last = first - 1;
    let (mut at, mut before) = (unit, crc(first_unit));
    loop {
        let boundary = at.next_multiple_of(unit);
        let next = last.checked_add(1);
        #[cfg(test)]
        let next = if last == 0 && seed == Seed::FirstCommitZero {
            Some(0)
        } else {
            next
        };
        let chains = |r: &Record| {
            Some(r.number) == next && (r.before == before || seed == Seed::AcceptsWrongPredecessor)
        };
        // At the boundary after a gap a record must also say that the accepted
        // record was flushed; where the two positions are one it need not.
        let aligned = (boundary != at)
            .then(|| record(bytes, boundary, unit, seed))
            .flatten();
        let successor = if aligned
            .as_ref()
            .is_some_and(|r| chains(r) && r.flushed >= last)
        {
            aligned
        } else {
            let direct = record(bytes, at, unit, seed);
            if direct.is_none()
                && aligned.is_some_and(|r| Some(r.number) == next || r.before == before)
            {
                return refuse(Rule::Sequence);
            }
            direct
        };
        let Some(record) = successor else { break };
        if !chains(&record) || record.flushed >= record.number {
            return refuse(Rule::Sequence);
        }
        if !record.padding_valid || record.entries.len() > MAX_BATCH {
            return refuse(Rule::Entries);
        }
        let batch = entries(&record.entries).ok_or(Outcome::CannotRecover(Rule::Entries))?;
        for (key, value) in batch {
            match value {
                Some(value) => rows.insert(key.to_vec(), value.to_vec()),
                None => rows.remove(key),
            };
        }
        last = record.number;
        (before, at) = (record.sum, record.end);
    }
    // No successor: every unit boundary from the next one to the file's end is read
    // for a record that passes its own checksum. "Later" is read as later than the
    // accepted record's end, so the next boundary itself is evidence.
    let aligned = at.next_multiple_of(unit);
    let mut boundary = aligned;
    #[cfg(test)]
    if seed == Seed::BoundaryAfterLongReplay && at >= 5 * UNIT {
        boundary += UNIT;
    }
    while boundary < bytes.len() {
        if record(bytes, boundary, unit, seed)
            .is_some_and(|r| r.padding_valid && r.flushed < r.number && r.flushed > last)
        {
            return refuse(Rule::LostFlushed);
        }
        boundary += unit;
    }
    if frozen && (bytes.len() > aligned || bytes[at..].iter().any(|&byte| byte != 0)) {
        return refuse(Rule::Sequence);
    }
    Ok((epoch, last))
}

/// A block or a page as an entry of the index names it: the first key, the offset, the
/// length and, for a page, the checksum that ends it.
type Named<'a> = (Option<&'a [u8]>, usize, usize, u32);

/// §7: the footer's index offset, root length, depth, root checksum and shape, once the
/// footer agrees with the manifest and with itself.
fn footer(bytes: &[u8], manifest: &Manifest) -> Option<(usize, usize, usize, u32, u64)> {
    let footer_at = bytes.len().checked_sub(32)?;
    let footer = sealed(&bytes[footer_at..])?;
    let index_at = footer_at.checked_sub(usize::try_from(u32_at(footer, 0)?).ok()?)?;
    let (root, depth) = (
        usize::from(u16_at(footer, 4)?),
        usize::from(u16_at(footer, 6)?),
    );
    (u32_at(bytes, footer_at + 28) == Some(manifest.run_footer)
        && u64_at(footer, 20)?.checked_add(1) == Some(manifest.first)
        && index_at >= 16
        && (4..=BLOCK.min(footer_at - index_at)).contains(&root)
        && (1..=32).contains(&depth))
    .then_some((
        index_at,
        root,
        depth,
        u32_at(footer, 8)?,
        u64_at(footer, 12)?,
    ))
}

/// §7: every page of the index from the root down, a level at a time, and the blocks the
/// leaf pages name, in order.
fn index<'a>(
    bytes: &'a [u8],
    (index_at, root, depth, sum, shape): (usize, usize, usize, u32, u64),
    seed: Seed,
) -> Result<Vec<Named<'a>>, Outcome> {
    let (count, max_key) = (shape & (u64::MAX >> 16), (shape >> 48) as usize);
    let footer_at = bytes.len() - 32;
    let mut level: Vec<Named> = alloc::vec![(None, footer_at - root, root, sum)];
    for height in (1..=depth).rev() {
        let Some(&(_, start, ..)) = level.first() else {
            return refuse(Rule::RunIndex);
        };
        let (mut below, mut greatest, mut longest): (Vec<Named>, Option<&[u8]>, _) =
            (Vec::new(), None, 0);
        for (mut first, at, length, sum) in level {
            let page = at.checked_add(length).and_then(|end| bytes.get(at..end));
            let stated = |page: &&[u8]| u32_at(page, length.wrapping_sub(4)) == Some(sum);
            let entries = match seed {
                #[cfg(test)]
                Seed::SkipsPageChecksum => page.and_then(|page| page.get(..length.checked_sub(4)?)),
                _ => page.filter(stated).and_then(sealed),
            };
            let Some(mut entries) = entries
                .filter(|entries| length <= BLOCK && (first.is_none() || !entries.is_empty()))
            else {
                return refuse(Rule::RunIndex);
            };
            // An entry above the leaves holds its page's checksum before the key.
            let head = if height > 1 { 18 } else { 14 };
            while !entries.is_empty() {
                let entry = (|| {
                    let key_end = head + usize::from(u16_at(entries, 0)?);
                    let key = entries.get(head..key_end)?;
                    let named = (
                        Some(key),
                        usize::try_from(u64_at(entries, 2)?).ok()?,
                        usize::try_from(u32_at(entries, 10)?).ok()?,
                        u32_at(entries, 14).filter(|_| height > 1).unwrap_or(0),
                    );
                    (valid_key(key)
                        && first.is_none_or(|first| first == key)
                        && greatest.is_none_or(|last| last < key)
                        && (height == depth || key.len() <= max_key))
                        .then_some((named, key, entries.get(key_end..)?))
                })();
                let Some((named, key, rest)) = entry else {
                    return refuse(Rule::RunIndex);
                };
                below.push(named);
                (first, greatest, entries) = (None, Some(key), rest);
                longest = longest.max(key.len());
            }
        }
        // What a level names is contiguous and ends where the level begins. The blocks
        // begin at byte 16 and end where the index does, which is where the leaves begin.
        let (low, high) = if height > 1 {
            (index_at, start)
        } else {
            (16, index_at)
        };
        let mut at = below.first().map_or(low, |named| named.1.max(low));
        for &(_, offset, length, _) in &below {
            // One entry of a one-byte key, to the largest entry, each with a checksum.
            if offset != at || (height == 1 && !(11..=MAX_BATCH + 4).contains(&length)) {
                return refuse(Rule::RunIndex);
            }
            at = at.saturating_add(length);
        }
        let leaves = height > 1 || (start == index_at && below.first().is_none_or(|b| b.1 == 16));
        if at != high || !leaves || (height == depth && (count == 0) != below.is_empty()) {
            return refuse(Rule::RunIndex);
        }
        if height == depth && (max_key > MAX_KEY || longest > max_key) {
            return refuse(Rule::RunFooter);
        }
        level = below;
    }
    Ok(level)
}

/// §7: validate the footer and the whole index before checking the blocks themselves.
fn run(bytes: &[u8], manifest: &Manifest, rows: &mut Rows, seed: Seed) -> Result<(), Outcome> {
    if u64::try_from(bytes.len()) != Ok(manifest.run_len) {
        return refuse(Rule::RunFooter);
    }
    check_header(bytes, RUN)?;
    let Some(fields) = footer(bytes, manifest) else {
        return refuse(Rule::RunFooter);
    };
    let (count, max_key) = (fields.4 & (u64::MAX >> 16), (fields.4 >> 48) as usize);
    let blocks = index(bytes, fields, seed)?;
    let (mut found, mut greatest, mut longest) = (0u64, None, 0);
    let limit = BLOCK;
    #[cfg(test)]
    let limit = limit >> (4 * usize::from(seed == Seed::SmallerBlock));
    for (first_key, at, length, _) in blocks {
        let block = &bytes[at..at + length];
        let body = match sealed(block) {
            Some(body) => Some(body),
            None if seed == Seed::SkipsBlockChecksum => block.get(..block.len().saturating_sub(4)),
            None => None,
        };
        let Some(body) = body.and_then(entries).filter(|body| {
            body.first().map(|(key, _)| *key) == first_key
                && (body.len() == 1 || block.len() <= limit)
        }) else {
            return refuse(Rule::RunBlock);
        };
        for (key, value) in body {
            // The index bounded the block, and so each entry, at 4 MiB.
            let Some(value) =
                value.filter(|_| key.len() <= max_key && greatest.is_none_or(|last| last < key))
            else {
                return refuse(Rule::RunBlock);
            };
            rows.insert(key.to_vec(), value.to_vec());
            greatest = Some(key);
            longest = longest.max(key.len());
            found += 1;
        }
    }
    if found != count || max_key != longest {
        return refuse(Rule::RunFooter);
    }
    Ok(())
}
