//! A reader of the byte store's files, written from the text of
//! LLP 1172.026.004.000 §4 to §7 and of nothing else. It reads and never writes.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;
#[cfg(test)]
extern crate std;

use alloc::{collections::BTreeMap, vec::Vec};
use exact_store_files::FileNumber;

#[cfg(test)]
mod cases_tests;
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
    /// A file of the store declares a format above the one this reader reads.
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
    /// §6: a count of logs above two is reserved.
    ReservedLogCount,
    /// §6: a live manifest names a file that is missing or empty.
    Missing,
    /// §4: a named file's header is damaged or of another kind.
    Header,
    /// §5: a log's first unit is damaged.
    FirstUnit,
    /// §5: a record at a later unit boundary proves that flushed bytes are gone.
    LostFlushed,
    /// §5 and LLP 1172.026.004 §2: a checksummed region holds entries no writer writes.
    Entries,
    /// §6 and §7: the run and the logs are not one uninterrupted sequence.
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
/// §6: the largest manifest, and the length a publish writes.
const SLOT: usize = 132;
/// §7: a block of more than one entry ends at or under this, checksum included.
const BLOCK: usize = 4096;
/// LLP 1172.026.004 §2: a key is 1 to 1,024 bytes.
const MAX_KEY: usize = 1024;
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

/// §4: the first 16 bytes of a file.
enum Head {
    /// The first eight bytes differ: not a byte store's file.
    Foreign,
    /// The format is above 1. Nothing after the format is read: a later format may
    /// lay out or cover its header differently, so its checksum is not judged.
    Higher(u16),
    Damaged,
    Good {
        kind: u8,
        unit: u8,
    },
}

fn head(bytes: &[u8]) -> Head {
    if bytes.get(..8) != Some(&MAGIC[..]) {
        return Head::Foreign;
    }
    match (u16_at(bytes, 8), bytes.get(..16).and_then(sealed)) {
        (Some(format), _) if format > FORMAT => Head::Higher(format),
        (Some(FORMAT), Some(covered)) => Head::Good {
            kind: covered[10],
            unit: covered[11],
        },
        _ => Head::Damaged,
    }
}

#[derive(Eq, PartialEq)]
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

/// §6: the fields after the header. The checksum "of all of it" is read as covering
/// those fields and not the header, which has its own; bytes after it are not read.
fn manifest(bytes: &[u8]) -> Option<Manifest> {
    let count = usize::try_from(u32_at(bytes, 52)?)
        .ok()
        .filter(|count| *count <= 16)?;
    let first_at = 56 + 4 * count;
    sealed(bytes.get(16..first_at + 12)?)?;
    Some(Manifest {
        generation: u64_at(bytes, 16)?,
        epoch: u64_at(bytes, 24)?,
        next: u32_at(bytes, 32)?,
        run: u32_at(bytes, 36)?,
        run_len: u64_at(bytes, 40)?,
        run_footer: u32_at(bytes, 48)?,
        logs: (0..count)
            .map(|i| u32_at(bytes, 56 + 4 * i))
            .collect::<Option<_>>()?,
        first: u64_at(bytes, first_at)?,
    })
}

enum Slot {
    /// Absent, empty, or zeros no longer than a slot.
    Blank,
    /// The store's magic, or a file that is a prefix of it, without a valid manifest.
    Torn,
    Foreign,
    Higher(u16),
    Valid(Manifest),
}

fn slot(bytes: &[u8]) -> Slot {
    if bytes.len() <= SLOT && bytes.iter().all(|byte| *byte == 0) {
        return Slot::Blank;
    }
    match head(bytes) {
        Head::Foreign if MAGIC.starts_with(bytes) => Slot::Torn,
        Head::Foreign => Slot::Foreign,
        Head::Higher(format) => Slot::Higher(format),
        Head::Good {
            kind: MANIFEST,
            unit: 0,
        } => manifest(bytes).map_or(Slot::Torn, Slot::Valid),
        _ => Slot::Torn,
    }
}

fn file(files: &Files, number: FileNumber) -> &[u8] {
    files.get(&number).map_or(&[], Vec::as_slice)
}

pub(crate) fn read_seeded(files: &Files, seed: Seed) -> Outcome {
    let slots = [slot(file(files, 0)), slot(file(files, 1))];
    // §6: "a higher format always refuses by version", whatever the other slot holds.
    if let Some(format) = slots.iter().find_map(|slot| match slot {
        Slot::Higher(format) => Some(*format),
        _ => None,
    }) {
        return Outcome::Unsupported { format };
    }
    let selected = match &slots {
        // The text gives two valid slots distinct generations. Equal generations
        // are accepted only when the slots say the same thing.
        [Slot::Valid(a), Slot::Valid(b)] if a.generation == b.generation && a != b => {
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

/// A file the live manifest names, with its header's unit byte.
fn named(files: &Files, number: FileNumber, kind: u8) -> Result<(&[u8], u8), Outcome> {
    let bytes = file(files, number);
    match head(bytes) {
        _ if bytes.is_empty() => refuse(Rule::Missing),
        Head::Higher(format) => Err(Outcome::Unsupported { format }),
        Head::Good { kind: found, unit } if found == kind => Ok((bytes, unit)),
        _ => refuse(Rule::Header),
    }
}

fn recover(files: &Files, manifest: &Manifest, seed: Seed) -> Result<Store, Outcome> {
    let mut rows = Rows::new();
    let mut epoch = manifest.epoch;
    // Commits are read as numbered from one, so a commit before the first is zero.
    let mut last_commit = manifest.first.saturating_sub(1);
    let mut names = manifest.logs.clone();
    names.extend((manifest.run != 0).then_some(manifest.run));
    let mut reserved = None;
    // Every name was handed out: above the slots, below the next number, and once.
    let handed_out = |number: &u32| (2..manifest.next).contains(number);
    if !names.iter().all(handed_out) || (1..names.len()).any(|i| names[i..].contains(&names[i - 1]))
    {
        return refuse(Rule::Manifest);
    }
    if manifest.logs.is_empty() {
        // §6: no run and no log is a reservation, initialization's or destroy's.
        let number = manifest.next.wrapping_sub(1);
        if manifest.run != 0 || !handed_out(&number) {
            return refuse(Rule::Manifest);
        }
        reserved = Some(number);
        let bytes = file(files, number);
        // Absent, empty or zeros of at most one unit: initialized under the reservation.
        if bytes.len() > UNIT || bytes.iter().any(|byte| *byte != 0) {
            let unit = match head(bytes) {
                Head::Higher(format) => return Err(Outcome::Unsupported { format }),
                Head::Good { kind: LOG, unit } => unit,
                _ => return refuse(Rule::Header),
            };
            let log = log(bytes, unit, true, &mut rows, seed)?;
            (epoch, last_commit) = (epoch.max(log.epoch), log.last);
        }
    } else {
        if manifest.logs.len() > 2 {
            return refuse(Rule::ReservedLogCount);
        }
        if manifest.run != 0 {
            let (bytes, unit) = named(files, manifest.run, RUN)?;
            if unit != 0 {
                return refuse(Rule::Header);
            }
            // §7: "The first commit not in the run is one more than the footer's last commit."
            if run(bytes, manifest, &mut rows, seed)?.checked_add(1) != Some(manifest.first) {
                return refuse(Rule::Sequence);
            }
        }
        // The oldest log begins at the first commit not in the run, and each later
        // log at the commit after the one before it ends: "one uninterrupted sequence".
        let mut begins = manifest.first;
        for number in &manifest.logs {
            let (bytes, unit) = named(files, *number, LOG)?;
            let log = log(bytes, unit, false, &mut rows, seed)?;
            if log.first != begins {
                return refuse(Rule::Sequence);
            }
            begins = log.next;
            (epoch, last_commit) = (epoch.max(log.epoch), log.last);
        }
    }
    // §6: "A numbered file unmentioned by the selected manifest is creation debris
    // regardless of its contents."
    let kept = |number: &FileNumber| names.contains(number) || reserved == Some(*number);
    let debris = files
        .keys()
        .copied()
        .filter(|number| *number > 1 && !kept(number))
        .collect();
    Ok(Store {
        rows: rows.into_iter().collect(),
        epoch,
        last_commit,
        run: (manifest.run != 0).then_some(manifest.run),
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
        let key = bytes
            .get(6..key_end)
            .filter(|key| (1..=MAX_KEY).contains(&key.len()))?;
        entries.push((key, (value != u32::MAX).then_some(bytes.get(key_end..end)?)));
        bytes = bytes.get(end..)?;
    }
    Some(entries)
}

struct Record {
    number: u64,
    flushed: u64,
    before: u32,
    sum: u32,
    entries: Vec<u8>,
    end: usize,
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
) -> Option<(Vec<u8>, usize)> {
    let (mut out, mut at) = (Vec::new(), start);
    while out.len() < want {
        if at != start && at % unit == 0 && seed != Seed::ReadsThroughContinuations {
            let zeros = bytes.get(at..at.checked_add(8)?)?;
            if zeros != [0; 8] && seed != Seed::AcceptsNonzeroContinuations {
                return None;
            }
            at += 8;
        }
        let take = (unit - at % unit).min(want - out.len());
        out.extend_from_slice(bytes.get(at..at.checked_add(take)?)?);
        at += take;
    }
    Some((out, at))
}

/// §5: a record whose two lengths agree, that fits in the file, and whose checksum holds.
fn record(bytes: &[u8], at: usize, unit: usize, seed: Seed) -> Option<Record> {
    let (lengths, _) = gather(bytes, at, 8, unit, seed)?;
    let length = u32_at(&lengths, 0).filter(|length| Some(!length) == u32_at(&lengths, 4))?;
    let (all, end) = gather(
        bytes,
        at,
        usize::try_from(length).ok()?.checked_add(32)?,
        unit,
        seed,
    )?;
    let covered = sealed(&all)?;
    Some(Record {
        number: u64_at(covered, 8)?,
        flushed: u64_at(covered, 16)?,
        before: u32_at(covered, 24)?,
        // "The checksum of the record before" is read as that record's own trailing
        // checksum, not a second checksum over the record with its trailer.
        sum: u32_at(&all, covered.len())?,
        entries: covered.get(28..)?.to_vec(),
        end,
    })
}

struct Log {
    epoch: u64,
    first: u64,
    /// The number the next record would carry.
    next: u64,
    /// The last commit accepted, or the commit before the log's first.
    last: u64,
}

/// §5: one log, its accepted records applied to `rows` in order.
fn log(
    bytes: &[u8],
    power: u8,
    reserved: bool,
    rows: &mut Rows,
    seed: Seed,
) -> Result<Log, Outcome> {
    // The header's unit is honoured from a 512-byte sector up to 4,096 bytes: the
    // text lets a calibration lower it within this format, and names no bounds.
    if !(9..=12).contains(&power) {
        return refuse(Rule::Header);
    }
    let unit = 1usize << power;
    // Only a reserved first log may be shorter than its unit (§6): its trailing
    // zeros were cut. The cut is accepted at any length that keeps the epoch record.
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
    if !zeros || first_unit.get(16..36).and_then(sealed).is_none() {
        return refuse(Rule::FirstUnit);
    }
    let mut log = Log {
        epoch,
        first,
        next: first,
        last: first.saturating_sub(1),
    };
    let (mut at, mut before) = (unit, crc(first_unit));
    loop {
        let boundary = at.next_multiple_of(unit);
        let chains = |r: &Record| {
            r.number == log.next && (r.before == before || seed == Seed::AcceptsWrongPredecessor)
        };
        // At the boundary after a gap a record must also say that the accepted
        // record was flushed; where the two positions are one it need not.
        let successor = record(bytes, boundary, unit, seed)
            .filter(|r| chains(r) && (boundary == at || r.flushed >= log.last))
            .or_else(|| record(bytes, at, unit, seed).filter(|r| boundary != at && chains(r)));
        let Some(record) = successor else { break };
        let Some(batch) = entries(&record.entries) else {
            return refuse(Rule::Entries);
        };
        for (key, value) in batch {
            match value {
                Some(value) => rows.insert(key.to_vec(), value.to_vec()),
                None => rows.remove(key),
            };
        }
        log.last = record.number;
        log.next = record.number.wrapping_add(1);
        (before, at) = (record.sum, record.end);
    }
    // No successor: every unit boundary from the next one to the file's end is read
    // for a record that passes its own checksum. "Later" is read as later than the
    // accepted record's end, so the next boundary itself is evidence.
    let mut boundary = at.next_multiple_of(unit);
    while boundary < bytes.len() {
        if record(bytes, boundary, unit, seed).is_some_and(|r| r.flushed > log.last) {
            return refuse(Rule::LostFlushed);
        }
        boundary += unit;
    }
    Ok(log)
}

/// §7: every row of the run into `rows`, and the footer's last commit. Unlike open,
/// which loads no data block, this reads and verifies every block.
fn run(bytes: &[u8], manifest: &Manifest, rows: &mut Rows, seed: Seed) -> Result<u64, Outcome> {
    let footer_at = bytes.len().checked_sub(32).filter(|at| *at >= 16);
    let footer = footer_at.and_then(|at| bytes.get(at..)).and_then(sealed);
    let fields =
        footer.and_then(|f| Some((u64_at(f, 0)?, u32_at(f, 8)?, u64_at(f, 12)?, u64_at(f, 20)?)));
    let (Some(footer_at), Some((index_at, index_len, shape, last))) = (footer_at, fields) else {
        return refuse(Rule::RunFooter);
    };
    if u64::try_from(bytes.len()) != Ok(manifest.run_len)
        || u32_at(bytes, footer_at + 28) != Some(manifest.run_footer)
    {
        return refuse(Rule::RunFooter);
    }
    // The header, the blocks, the index and the footer are contiguous.
    let index_end = index_at.checked_add(u64::from(index_len));
    let index = usize::try_from(index_at)
        .ok()
        .filter(|at| *at >= 16 && index_end == u64::try_from(footer_at).ok());
    let Some((index_at, mut index)) =
        index.and_then(|at| Some((at, sealed(bytes.get(at..footer_at)?)?)))
    else {
        return refuse(Rule::RunIndex);
    };
    let (count, max_key) = (shape & (u64::MAX >> 16), shape >> 48);
    let (mut at, mut found) = (16usize, 0u64);
    let mut longest = 0;
    let mut greatest: Option<Vec<u8>> = None;
    while !index.is_empty() {
        let entry = (|| {
            let key_end = 14 + usize::from(u16_at(index, 0)?);
            let length = usize::try_from(u32_at(index, 10)?).ok()?;
            let end = at.checked_add(length).filter(|end| *end <= index_at)?;
            (u64_at(index, 2)? == u64::try_from(at).ok()?).then_some(())?;
            Some((
                index.get(14..key_end)?,
                bytes.get(at..end)?,
                index.get(key_end..)?,
                end,
            ))
        })();
        let Some((first_key, block, rest, end)) = entry else {
            return refuse(Rule::RunIndex);
        };
        let body = match sealed(block) {
            Some(body) => Some(body),
            None if seed == Seed::SkipsBlockChecksum => block.get(..block.len().saturating_sub(4)),
            None => None,
        };
        let Some(body) = body.and_then(entries).filter(|body| {
            body.first().is_some_and(|(key, _)| *key == first_key)
                && (body.len() == 1 || block.len() <= BLOCK)
        }) else {
            return refuse(Rule::RunBlock);
        };
        for (key, value) in body {
            // Keys increase through the whole run, and a run contains no deletes.
            let Some(value) = value.filter(|_| greatest.as_deref().is_none_or(|g| g < key)) else {
                return refuse(Rule::RunBlock);
            };
            longest = longest.max(key.len() as u64);
            rows.insert(key.to_vec(), value.to_vec());
            greatest = Some(key.to_vec());
            found += 1;
        }
        (index, at) = (rest, end);
    }
    if at != index_at {
        return refuse(Rule::RunIndex);
    }
    if found != count || (max_key != 0 && max_key != longest) {
        return refuse(Rule::RunFooter);
    }
    Ok(last)
}
