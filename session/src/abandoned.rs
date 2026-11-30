//! Bounded abandoned-ticket provenance ring (LLP 1194 D3.2, amending LLP 1172.025 A2a).
//!
//! Keeps at most `RAM_CAP` (1,024) explanatory provenance records in RAM, spilling
//! evicted records into a two-segment on-disk FIFO ring capped strictly at
//! `DISK_CAP_BYTES` (16 MiB) inside an exclusively created `0700` directory accessed
//! solely through a retained directory descriptor with `O_NOFOLLOW | O_CLOEXEC` and
//! `0600` files.
//!
//! Fixed-size Bloom filters bound retained retirement metadata to constant memory
//! (132 KiB total regardless of holder churn or restore count), preventing both
//! unbounded map growth and cross-pair rectangle fabrication while keeping
//! `StaleGeneration` refusal unconditional with zero disk I/O on the hot path.
use crate::api::{self, ProvenanceExpired};
use exact_engine_api::{CapabilityInfo, Kind, Recovery, Ticket};
use rustix::{
    fs::{fstat, openat, unlinkat, AtFlags, FileType, Mode, OFlags},
    io::Errno,
};
use std::{
    collections::{hash_map::RandomState, BTreeMap, HashMap, VecDeque},
    fs::{self, DirBuilder, File},
    hash::{BuildHasher, Hasher},
    io::{Read, Write},
    os::unix::fs::DirBuilderExt,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

pub(crate) const RAM_CAP: usize = 1_024;
pub(crate) const DISK_CAP_BYTES: u64 = 16 * 1024 * 1024;

/// 64 KiB fixed bitset (524,288 bits) for evicted `(session, owner, kind, ticket, gen)` holders.
const HOLDER_BLOOM_WORDS: usize = 8_192;
/// 16 KiB fixed bitset (131,072 bits) for provenance records rotated past the 16 MiB disk cap.
const EXPIRED_BLOOM_WORDS: usize = 2_048;
/// 2 KiB fixed bitset (16,384 bits) per active/older spill segment tracking exact `(ticket, gen)`
/// pairs written to that segment so corrupt newer segments conservatively block stale older reads.
const SEGMENT_BLOOM_WORDS: usize = 256;

static SPILL_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Clone)]
pub(crate) struct Abandoned {
    pub(crate) capability: CapabilityInfo,
    pub(crate) why: api::Requested,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum AbandonedLookup {
    Found(Box<api::Requested>),
    Expired(ProvenanceExpired),
    SpillUnreadable,
    NotFound,
}

/// Wire tuple in spill JSONL: `Some(why)` is a full provenance record;
/// `None` is a compact chronological tombstone for an oversized record (> half_cap);
/// the `u64` is a monotonic spill attempt sequence number used to order spills against lost attempts.
type SpillRecord = (CapabilityInfo, Option<api::Requested>, u64);

enum SpillScan {
    Found(api::Requested, u64),
    OversizedExpired(u64),
    Absent,
    Error,
}

#[derive(Default)]
struct SegmentStats {
    bytes: u64,
    count: u64,
    pairs: FixedBloom<SEGMENT_BLOOM_WORDS>,
}

#[derive(Default)]
struct RamBucket {
    newest: u64,
    by_generation: BTreeMap<u64, Abandoned>,
}

struct FixedBloom<const WORDS: usize> {
    bits: Box<[u64; WORDS]>,
}

impl<const WORDS: usize> Default for FixedBloom<WORDS> {
    fn default() -> Self {
        Self {
            bits: Box::new([0u64; WORDS]),
        }
    }
}

impl<const WORDS: usize> FixedBloom<WORDS> {
    fn hashes(bytes: &[u8]) -> (u64, u64) {
        // Two independent FNV-1a/SplitMix64 hashes for double-hashing k=6 probes.
        let mut h1: u64 = 0xcbf2_9ce4_8422_2325;
        let mut h2: u64 = 0x9e37_79b9_7f4a_7c15;
        for &b in bytes {
            h1 ^= u64::from(b);
            h1 = h1.wrapping_mul(0x0000_0100_0000_01b3);
            h2 = h2
                .wrapping_add(u64::from(b))
                .wrapping_mul(0xbf58_476d_1ce4_e5b9);
            h2 ^= h2 >> 27;
        }
        h1 ^= h1 >> 33;
        h1 = h1.wrapping_mul(0xff51_afd7_ed55_8ccd);
        h1 ^= h1 >> 33;
        h2 ^= h2 >> 31;
        h2 = h2.wrapping_mul(0x94d0_49bb_1331_11eb);
        h2 ^= h2 >> 31;
        (h1, h2 | 1)
    }

    fn insert(&mut self, key: &[u8]) {
        let total_bits = (WORDS * 64) as u64;
        let (h1, h2) = Self::hashes(key);
        for i in 0..6u64 {
            let bit = h1.wrapping_add(i.wrapping_mul(h2)) % total_bits;
            self.bits[(bit / 64) as usize] |= 1u64 << (bit % 64);
        }
    }

    fn contains(&self, key: &[u8]) -> bool {
        let total_bits = (WORDS * 64) as u64;
        let (h1, h2) = Self::hashes(key);
        for i in 0..6u64 {
            let bit = h1.wrapping_add(i.wrapping_mul(h2)) % total_bits;
            if (self.bits[(bit / 64) as usize] & (1u64 << (bit % 64))) == 0 {
                return false;
            }
        }
        true
    }
}

fn kind_tag(kind: Kind) -> u8 {
    match kind {
        Kind::OneShot => 1,
        Kind::Subscription => 2,
        Kind::Durable(Recovery::Idempotent) => 3,
        Kind::Durable(Recovery::Unknown) => 4,
    }
}

fn holder_key(cap: &CapabilityInfo) -> [u8; 33] {
    let mut buf = [0u8; 33];
    buf[0..8].copy_from_slice(&cap.session.to_le_bytes());
    buf[8..16].copy_from_slice(&cap.owner.to_le_bytes());
    buf[16] = kind_tag(cap.kind);
    buf[17..25].copy_from_slice(&cap.ticket.to_le_bytes());
    buf[25..33].copy_from_slice(&cap.generation.to_le_bytes());
    buf
}

fn expired_pair_key(ticket: Ticket, generation: u64) -> [u8; 16] {
    let mut buf = [0u8; 16];
    buf[0..8].copy_from_slice(&ticket.to_le_bytes());
    buf[8..16].copy_from_slice(&generation.to_le_bytes());
    buf
}

struct SpillHandle {
    path: PathBuf,
    dir_fd: File,
}

impl Drop for SpillHandle {
    fn drop(&mut self) {
        // Only remove files and the directory we exclusively created.
        for name in ["abandoned-0.jsonl", "abandoned-1.jsonl"] {
            let _ = unlinkat(&self.dir_fd, name, AtFlags::empty());
        }
        let _ = fs::remove_dir(&self.path);
    }
}

pub(crate) struct AbandonedStore {
    ram_cap: usize,
    disk_cap_bytes: u64,
    ram_ring: VecDeque<(Ticket, u64)>,
    ram_by_ticket: HashMap<Ticket, RamBucket>,
    /// Fixed 64 KiB Bloom filter of exact evicted `(session, owner, kind, ticket, generation)`
    /// tuples so `StaleGeneration` enforcement stays O(1) in time and memory with zero disk I/O.
    evicted_holders: FixedBloom<HOLDER_BLOOM_WORDS>,
    evicted_holder_count: u64,
    /// Fixed 16 KiB Bloom filters for `(ticket, generation)` and `ticket` rotated past 16 MiB.
    expired_pairs: FixedBloom<EXPIRED_BLOOM_WORDS>,
    expired_tickets: FixedBloom<EXPIRED_BLOOM_WORDS>,
    expired_count: u64,
    /// Fixed 16 KiB Bloom filters for `(ticket, generation)` and `ticket` lost to spill I/O errors
    /// (reported as `SpillUnreadable`, never mislabeled as 16 MiB capacity expiry).
    lost_pairs: FixedBloom<EXPIRED_BLOOM_WORDS>,
    lost_tickets: FixedBloom<EXPIRED_BLOOM_WORDS>,
    lost_count: u64,
    spill_seq: u64,
    last_lost_seq: u64,
    spill: Option<SpillHandle>,
    spill_disabled: bool,
    active_segment: usize,
    segments: [SegmentStats; 2],
}

impl Default for AbandonedStore {
    fn default() -> Self {
        Self::new(RAM_CAP, DISK_CAP_BYTES)
    }
}

impl AbandonedStore {
    pub(crate) fn new(ram_cap: usize, disk_cap_bytes: u64) -> Self {
        Self {
            ram_cap: ram_cap.max(1),
            disk_cap_bytes: disk_cap_bytes.max(2),
            ram_ring: VecDeque::new(),
            ram_by_ticket: HashMap::new(),
            evicted_holders: FixedBloom::default(),
            evicted_holder_count: 0,
            expired_pairs: FixedBloom::default(),
            expired_tickets: FixedBloom::default(),
            expired_count: 0,
            lost_pairs: FixedBloom::default(),
            lost_tickets: FixedBloom::default(),
            lost_count: 0,
            spill_seq: 0,
            last_lost_seq: 0,
            spill: None,
            spill_disabled: false,
            active_segment: 0,
            segments: [SegmentStats::default(), SegmentStats::default()],
        }
    }

    pub(crate) fn insert(&mut self, entry: Abandoned) {
        let ticket = entry.capability.ticket;
        let generation = entry.capability.generation;
        let bucket = self.ram_by_ticket.entry(ticket).or_default();
        // Generation stamps are non-monotonic hashes, so insertion order defines newest.
        bucket.newest = generation;
        let replaced = bucket.by_generation.insert(generation, entry).is_some();
        if replaced {
            if let Some(pos) = self
                .ram_ring
                .iter()
                .position(|&(t, g)| t == ticket && g == generation)
            {
                self.ram_ring.remove(pos);
            }
        }
        self.ram_ring.push_back((ticket, generation));
        while self.ram_ring.len() > self.ram_cap {
            self.evict_oldest_from_ram();
        }
    }

    /// Hot-path O(1) check used by tests: never touches disk.
    #[cfg(test)]
    pub(crate) fn is_abandoned_holder(&self, claimed: &CapabilityInfo) -> bool {
        if let Some(bucket) = self.ram_by_ticket.get(&claimed.ticket) {
            if let Some(entry) = bucket.by_generation.get(&claimed.generation) {
                if same_holder(claimed, &entry.capability) {
                    return true;
                }
            }
        }
        self.is_evicted_holder(claimed)
    }

    /// Returns whether `ticket` has any entry in RAM (preserving `AuthorizationStep` accounting).
    pub(crate) fn has_ram_ticket(&self, ticket: Ticket) -> bool {
        self.ram_by_ticket.contains_key(&ticket)
    }

    /// Looks up exact `(ticket, generation)` inside the RAM ring only.
    pub(crate) fn get_ram(&self, ticket: Ticket, generation: u64) -> Option<&Abandoned> {
        self.ram_by_ticket
            .get(&ticket)
            .and_then(|bucket| bucket.by_generation.get(&generation))
    }

    /// Checks the fixed-size evicted holder filter in O(1) time with zero disk I/O.
    pub(crate) fn is_evicted_holder(&self, claimed: &CapabilityInfo) -> bool {
        self.evicted_holder_count > 0 && self.evicted_holders.contains(&holder_key(claimed))
    }

    /// Cold-path `why <ticket>[@<gen>]` lookup: RAM ring → disk spill ring → `ProvenanceExpired`.
    pub(crate) fn lookup_why(&self, ticket: Ticket, generation: Option<u64>) -> AbandonedLookup {
        if let Some(bucket) = self.ram_by_ticket.get(&ticket) {
            let hit = match generation {
                Some(gen) => bucket.by_generation.get(&gen),
                None => bucket
                    .by_generation
                    .get(&bucket.newest)
                    .or_else(|| bucket.by_generation.values().next_back()),
            };
            if let Some(entry) = hit {
                return AbandonedLookup::Found(Box::new(entry.why.clone()));
            }
        }
        match self.scan_spill(ticket, generation) {
            SpillScan::Found(found, seq) => {
                // Only reject a clean spill match if a lost attempt for this ticket/pair
                // occurred at or after this record's spill sequence.
                if self.is_lost(ticket, generation) && seq <= self.last_lost_seq {
                    return AbandonedLookup::SpillUnreadable;
                }
                return AbandonedLookup::Found(Box::new(found));
            }
            SpillScan::OversizedExpired(seq) => {
                if self.is_lost(ticket, generation) && seq <= self.last_lost_seq {
                    return AbandonedLookup::SpillUnreadable;
                }
                return AbandonedLookup::Expired(ProvenanceExpired {
                    ticket,
                    generation,
                    cap_bytes: self.disk_cap_bytes,
                    uncertain: false,
                });
            }
            SpillScan::Error => return AbandonedLookup::SpillUnreadable,
            SpillScan::Absent => {}
        }
        if self.is_lost(ticket, generation) {
            return AbandonedLookup::SpillUnreadable;
        }
        if self.is_expired(ticket, generation) {
            return AbandonedLookup::Expired(ProvenanceExpired {
                ticket,
                generation,
                cap_bytes: self.disk_cap_bytes,
                uncertain: true,
            });
        }
        AbandonedLookup::NotFound
    }

    /// Returns `true` only when exact retained evidence (RAM or intact disk spill/tombstone)
    /// proves `(ticket, generation)` existed; never fabricates a reference from a Bloom hit.
    pub(crate) fn has_reference(&self, ticket: Ticket, generation: u64) -> bool {
        matches!(
            self.lookup_why(ticket, Some(generation)),
            AbandonedLookup::Found(_)
                | AbandonedLookup::Expired(ProvenanceExpired {
                    uncertain: false,
                    ..
                })
        )
    }

    #[cfg(test)]
    pub(crate) fn ram_len(&self) -> usize {
        self.ram_ring.len()
    }

    #[cfg(test)]
    pub(crate) fn disk_bytes(&self) -> u64 {
        self.segments[0].bytes + self.segments[1].bytes
    }

    #[cfg(test)]
    pub(crate) fn expired_count(&self) -> u64 {
        self.expired_count
    }

    fn is_lost(&self, ticket: Ticket, generation: Option<u64>) -> bool {
        if self.lost_count == 0 {
            return false;
        }
        match generation {
            Some(gen) => self.lost_pairs.contains(&expired_pair_key(ticket, gen)),
            None => self.lost_tickets.contains(&ticket.to_le_bytes()),
        }
    }

    fn record_lost_entry(&mut self, ticket: Ticket, generation: u64, seq: u64) {
        self.lost_count = self.lost_count.saturating_add(1);
        self.last_lost_seq = self.last_lost_seq.max(seq);
        self.lost_pairs
            .insert(&expired_pair_key(ticket, generation));
        self.lost_tickets.insert(&ticket.to_le_bytes());
    }

    fn is_expired(&self, ticket: Ticket, generation: Option<u64>) -> bool {
        if self.expired_count == 0 {
            return false;
        }
        match generation {
            Some(gen) => self.expired_pairs.contains(&expired_pair_key(ticket, gen)),
            None => self.expired_tickets.contains(&ticket.to_le_bytes()),
        }
    }

    fn record_expired_entry(&mut self, ticket: Ticket, generation: u64) {
        self.expired_count = self.expired_count.saturating_add(1);
        self.expired_pairs
            .insert(&expired_pair_key(ticket, generation));
        self.expired_tickets.insert(&ticket.to_le_bytes());
    }

    fn evict_oldest_from_ram(&mut self) {
        let Some((ticket, generation)) = self.ram_ring.pop_front() else {
            return;
        };
        let Some(entry) = self
            .ram_by_ticket
            .get_mut(&ticket)
            .and_then(|bucket| bucket.by_generation.remove(&generation))
        else {
            return;
        };
        let remove_bucket = if let Some(bucket) = self.ram_by_ticket.get_mut(&ticket) {
            if bucket.by_generation.is_empty() {
                true
            } else {
                if bucket.newest == generation {
                    if let Some(&(_, latest)) =
                        self.ram_ring.iter().rev().find(|&&(t, _)| t == ticket)
                    {
                        bucket.newest = latest;
                    }
                }
                false
            }
        } else {
            false
        };
        if remove_bucket {
            self.ram_by_ticket.remove(&ticket);
        }
        self.evicted_holders.insert(&holder_key(&entry.capability));
        self.evicted_holder_count = self.evicted_holder_count.saturating_add(1);
        self.spill_to_disk(&entry);
    }

    fn ensure_spill(&mut self) -> bool {
        if self.spill.is_some() {
            return !self.spill_disabled;
        }
        if self.spill_disabled {
            return false;
        }
        let base = std::env::temp_dir();
        let pid = std::process::id();
        for attempt in 0..32u32 {
            let seq = SPILL_COUNTER.fetch_add(1, Ordering::Relaxed);
            let mut h1 = RandomState::new().build_hasher();
            let mut h2 = RandomState::new().build_hasher();
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos());
            h1.write_u128(nanos);
            h1.write_u64(seq);
            h2.write_u32(pid);
            h2.write_u32(attempt);
            let name = format!("exact-abandoned-{:016x}{:016x}", h1.finish(), h2.finish());
            let path = base.join(name);
            let mut builder = DirBuilder::new();
            builder.mode(0o700);
            match builder.create(&path) {
                Ok(()) => {
                    let flags =
                        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
                    match openat(rustix::fs::CWD, &path, flags, Mode::empty()) {
                        Ok(fd) => {
                            self.spill = Some(SpillHandle {
                                path,
                                dir_fd: File::from(fd),
                            });
                            return true;
                        }
                        Err(_) => {
                            let _ = fs::remove_dir(&path);
                            self.spill_disabled = true;
                            return false;
                        }
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(_) => {
                    self.spill_disabled = true;
                    return false;
                }
            }
        }
        self.spill_disabled = true;
        false
    }

    fn segment_name(index: usize) -> &'static str {
        if index == 0 {
            "abandoned-0.jsonl"
        } else {
            "abandoned-1.jsonl"
        }
    }

    fn read_segment_records(&self, index: usize) -> Result<Vec<SpillRecord>, ()> {
        let seg = &self.segments[index];
        let expected = seg.count;
        let expected_bytes = seg.bytes;
        if expected == 0 {
            return Ok(Vec::new());
        }
        let max_bytes = (self.disk_cap_bytes / 2).max(1);
        if expected_bytes > max_bytes {
            return Err(());
        }
        let Some(spill) = &self.spill else {
            return Err(());
        };
        let name = Self::segment_name(index);
        let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK;
        let Ok(fd) = openat(&spill.dir_fd, name, flags, Mode::empty()) else {
            return Err(());
        };
        let Ok(st) = fstat(&fd) else {
            return Err(());
        };
        if FileType::from_raw_mode(st.st_mode) != FileType::RegularFile {
            return Err(());
        }
        if st.st_size < 0 || (st.st_size as u64) != expected_bytes {
            return Err(());
        }
        let file = File::from(fd);
        let mut buf = Vec::with_capacity(expected_bytes as usize);
        let Ok(read) = file
            .take(expected_bytes.saturating_add(1))
            .read_to_end(&mut buf)
        else {
            return Err(());
        };
        if (read as u64) != expected_bytes {
            return Err(());
        }
        let Ok(text) = std::str::from_utf8(&buf) else {
            return Err(());
        };
        let mut records = Vec::new();
        for line in text.lines() {
            if (records.len() as u64) >= expected {
                return Err(());
            }
            let Ok(rec) = serde_json::from_str::<SpillRecord>(line) else {
                return Err(());
            };
            records.push(rec);
        }
        if (records.len() as u64) != expected {
            return Err(());
        }
        Ok(records)
    }

    fn expire_segment_records(&mut self, index: usize) -> Result<(), ()> {
        let records = self.read_segment_records(index)?;
        for (cap, _, _) in records {
            self.record_expired_entry(cap.ticket, cap.generation);
        }
        Ok(())
    }

    fn spill_to_disk(&mut self, entry: &Abandoned) {
        let ticket = entry.capability.ticket;
        let generation = entry.capability.generation;
        self.spill_seq = self.spill_seq.saturating_add(1);
        let seq = self.spill_seq;
        let half_cap = (self.disk_cap_bytes / 2).max(1);
        let Ok(mut line) = serde_json::to_vec(&(&entry.capability, Some(&entry.why), seq)) else {
            self.record_lost_entry(ticket, generation, seq);
            return;
        };
        line.push(b'\n');
        if (line.len() as u64) > half_cap {
            // Preserve chronological newest-record ordering by writing a compact
            // Oversized tombstone (`(cap, None, seq)`) into the spill ring when it fits.
            let Ok(mut tomb) =
                serde_json::to_vec(&(&entry.capability, Option::<&api::Requested>::None, seq))
            else {
                self.record_lost_entry(ticket, generation, seq);
                return;
            };
            tomb.push(b'\n');
            if (tomb.len() as u64) > half_cap {
                self.record_lost_entry(ticket, generation, seq);
                return;
            }
            line = tomb;
        }
        let line_len = line.len() as u64;
        if !self.ensure_spill() {
            self.record_lost_entry(ticket, generation, seq);
            return;
        }
        if self.segments[self.active_segment].bytes + line_len > half_cap {
            let next = 1 - self.active_segment;
            if self.expire_segment_records(next).is_err() {
                self.spill_disabled = true;
                self.record_lost_entry(ticket, generation, seq);
                return;
            }
            let next_name = Self::segment_name(next);
            let removed = {
                let spill = self.spill.as_ref().expect("spill initialized");
                match unlinkat(&spill.dir_fd, next_name, AtFlags::empty()) {
                    Ok(()) | Err(Errno::NOENT) => true,
                    Err(_) => false,
                }
            };
            if !removed {
                self.spill_disabled = true;
                self.record_lost_entry(ticket, generation, seq);
                return;
            }
            self.segments[next] = SegmentStats::default();
            self.active_segment = next;
        }
        let active_name = Self::segment_name(self.active_segment);
        let prev_bytes = self.segments[self.active_segment].bytes;
        let spill = self.spill.as_ref().expect("spill initialized");
        let flags = OFlags::WRONLY
            | OFlags::CREATE
            | OFlags::APPEND
            | OFlags::NOFOLLOW
            | OFlags::CLOEXEC
            | OFlags::NONBLOCK;
        let Ok(fd) = openat(
            &spill.dir_fd,
            active_name,
            flags,
            Mode::from_bits_truncate(0o600),
        ) else {
            self.spill_disabled = true;
            self.record_lost_entry(ticket, generation, seq);
            return;
        };
        let is_regular = fstat(&fd)
            .map(|st| FileType::from_raw_mode(st.st_mode) == FileType::RegularFile)
            .unwrap_or(false);
        if !is_regular {
            self.spill_disabled = true;
            self.record_lost_entry(ticket, generation, seq);
            return;
        }
        let mut file = File::from(fd);
        if file.write_all(&line).is_err() {
            let _ = file.set_len(prev_bytes);
            self.spill_disabled = true;
            self.record_lost_entry(ticket, generation, seq);
            return;
        }
        let seg = &mut self.segments[self.active_segment];
        seg.bytes += line_len;
        seg.count += 1;
        seg.pairs.insert(&expired_pair_key(ticket, generation));
    }

    fn scan_spill(&self, ticket: Ticket, generation: Option<u64>) -> SpillScan {
        enum BestMatch {
            Full(api::Requested, u64),
            Oversized(u64),
        }
        if self.spill.is_none() {
            return SpillScan::Absent;
        }
        let older = 1 - self.active_segment;
        let newer = self.active_segment;
        let mut best: Option<BestMatch> = None;
        let mut best_segment: Option<usize> = None;
        let mut older_error = false;
        let mut newer_error = false;
        for index in [older, newer] {
            if self.segments[index].count == 0 {
                continue;
            }
            let Ok(records) = self.read_segment_records(index) else {
                if index == newer {
                    newer_error = true;
                } else {
                    older_error = true;
                }
                continue;
            };
            for (cap, why, seq) in records {
                if cap.ticket != ticket {
                    continue;
                }
                if generation.is_none_or(|want| cap.generation == want) {
                    best = Some(match why {
                        Some(why) => BestMatch::Full(why, seq),
                        None => BestMatch::Oversized(seq),
                    });
                    best_segment = Some(index);
                }
            }
        }
        // Accept a match only when its segment decoded completely without error and,
        // if matched in the older segment while the newer segment errored, retained
        // metadata proves the newer segment cannot contain a superseding record.
        let matched_segment_errored = (best_segment == Some(newer) && newer_error)
            || (best_segment == Some(older) && older_error);
        let newer_may_supersede = best_segment == Some(older)
            && newer_error
            && match generation {
                None => true,
                Some(gen) => self.segments[newer]
                    .pairs
                    .contains(&expired_pair_key(ticket, gen)),
            };
        if best.is_some() && (matched_segment_errored || newer_may_supersede) {
            return SpillScan::Error;
        }
        match best {
            Some(BestMatch::Full(why, seq)) => SpillScan::Found(why, seq),
            Some(BestMatch::Oversized(seq)) => SpillScan::OversizedExpired(seq),
            None if older_error || newer_error => SpillScan::Error,
            None => SpillScan::Absent,
        }
    }
}

#[cfg(test)]
fn same_holder(claimed: &CapabilityInfo, held: &CapabilityInfo) -> bool {
    claimed.session == held.session && claimed.owner == held.owner && claimed.kind == held.kind
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{Cited, Handler, How, Input, Requested, Settled};

    fn make_entry(ticket: Ticket, generation: u64, padding: &str) -> Abandoned {
        Abandoned {
            capability: CapabilityInfo {
                session: 42,
                generation,
                owner: 7,
                ticket,
                kind: Kind::OneShot,
            },
            why: Requested {
                ticket,
                issued: Cited {
                    turn: generation,
                    checkpoint: format!("cp-{generation}"),
                    input: Input::Other {
                        kind: padding.to_string(),
                    },
                },
                handler: Handler::Absent,
                from: Some("items".into()),
                settled: Some(Settled {
                    how: How::Cancelled,
                    by: Cited {
                        turn: generation,
                        checkpoint: format!("r-{generation}"),
                        input: Input::Other {
                            kind: "restore".into(),
                        },
                    },
                    because: format!("abandoned generation {generation}"),
                }),
            },
        }
    }

    #[test]
    fn ram_cap_and_16mib_disk_ring_enforce_bounds_provenance_expired_and_stale_generation() {
        let mut store = AbandonedStore::default();
        // Use ~4 KiB padding per record so 5,500 entries exceed 16 MiB (>22 MiB) on disk.
        let pad = "x".repeat(4096);
        let first = make_entry(1, 10, &pad);
        let first_cap = first.capability.clone();
        store.insert(first);
        for i in 2..=5_500u64 {
            store.insert(make_entry(i, i * 10, &pad));
            assert!(
                store.ram_len() <= RAM_CAP,
                "RAM ring exceeded {RAM_CAP}: {}",
                store.ram_len()
            );
            assert!(
                store.disk_bytes() <= DISK_CAP_BYTES,
                "disk ring exceeded {DISK_CAP_BYTES}: {}",
                store.disk_bytes()
            );
        }
        assert_eq!(store.ram_len(), RAM_CAP);
        assert!(
            store.expired_count() > 0,
            "expected disk rotation past 16 MiB"
        );
        assert!(store.disk_bytes() <= DISK_CAP_BYTES);

        // Oldest entry rotated past 16 MiB returns typed uncertain ProvenanceExpired
        // and does NOT claim exact reference existence from a Bloom-only hit.
        assert_eq!(
            store.lookup_why(1, Some(10)),
            AbandonedLookup::Expired(ProvenanceExpired {
                ticket: 1,
                generation: Some(10),
                cap_bytes: DISK_CAP_BYTES,
                uncertain: true,
            })
        );
        assert!(!store.has_reference(1, 10));
        // Never-issued (ticket, generation) inside the numerical range is NOT fabricated.
        assert_eq!(store.lookup_why(1, Some(15)), AbandonedLookup::NotFound);
        assert!(!store.has_reference(1, 15));
        let fabricated = CapabilityInfo {
            ticket: 1,
            generation: 15,
            ..first_cap.clone()
        };
        assert!(!store.is_abandoned_holder(&fabricated));

        // Recent entry inside the 1,024 RAM ring still returns full provenance.
        assert!(matches!(
            store.lookup_why(5_500, Some(55_000)),
            AbandonedLookup::Found(r) if r.ticket == 5_500
        ));
        // Spilled entry still within the active 16 MiB disk ring returns full provenance.
        assert!(matches!(
            store.lookup_why(4_000, Some(40_000)),
            AbandonedLookup::Found(r) if r.ticket == 4_000
        ));
        // Evicted capability STILL unconditionally refuses as StaleGeneration in O(1).
        assert!(store.is_abandoned_holder(&first_cap));
        // Wrong session or wrong owner never false-positives as StaleGeneration.
        let mut wrong_session = first_cap.clone();
        wrong_session.session = 999;
        assert!(!store.is_abandoned_holder(&wrong_session));
        let mut wrong_owner = first_cap.clone();
        wrong_owner.owner = 999;
        assert!(!store.is_abandoned_holder(&wrong_owner));
    }

    #[test]
    fn w10_1000_vs_8000_restores_keeps_ram_constant_even_with_distinct_holders() {
        for total in [1_000u64, 8_000u64] {
            let mut store = AbandonedStore::default();
            for i in 1..=total {
                let mut e = make_entry(i, i, "short");
                e.capability.owner = i; // distinct holder per entry: fixed Bloom stays O(1) RAM
                store.insert(e);
            }
            assert!(store.ram_len() <= RAM_CAP);
            assert_eq!(store.ram_len(), (total as usize).min(RAM_CAP));
            assert!(store.disk_bytes() <= DISK_CAP_BYTES);
            let mut first = make_entry(1, 1, "").capability;
            first.owner = 1;
            let mut last = make_entry(total, total, "").capability;
            last.owner = total;
            assert!(store.is_abandoned_holder(&first));
            assert!(store.is_abandoned_holder(&last));
        }
    }

    #[test]
    fn unreadable_newer_spill_segment_returns_spill_unreadable_for_unqualified_lookup() {
        let mut store = AbandonedStore::new(1, 2_000);
        // Segment 0 receives (ticket 7, gen 1); segment 1 receives (ticket 7, gen 2).
        store.insert(make_entry(7, 1, &"a".repeat(500)));
        store.insert(make_entry(7, 2, &"b".repeat(500)));
        store.insert(make_entry(8, 3, "c"));
        assert_eq!(store.active_segment, 1);
        assert!(store.segments[0].count >= 1 && store.segments[1].count >= 1);
        // Remove the newer segment out from under the spill directory to simulate read loss.
        let spill = store.spill.as_ref().unwrap();
        let newer_name = AbandonedStore::segment_name(store.active_segment);
        unlinkat(&spill.dir_fd, newer_name, AtFlags::empty()).unwrap();
        // Exact lookup for older generation still succeeds from intact older segment.
        assert!(matches!(
            store.lookup_why(7, Some(1)),
            AbandonedLookup::Found(r) if r.issued.turn == 1
        ));
        // Unqualified lookup must NOT silently return stale gen 1 or report cap expiry.
        assert_eq!(store.lookup_why(7, None), AbandonedLookup::SpillUnreadable);
        // Exact lookup for missing gen 2 in the unreadable newer segment also reports SpillUnreadable.
        assert_eq!(
            store.lookup_why(7, Some(2)),
            AbandonedLookup::SpillUnreadable
        );
    }

    #[test]
    fn oversized_newer_generation_does_not_return_older_spilled_generation() {
        let mut store = AbandonedStore::new(1, 2_000);
        // Gen 1 fits inside half_cap (1,000 bytes); gen 2 exceeds half_cap and spills as tombstone.
        store.insert(make_entry(7, 1, "ok"));
        store.insert(make_entry(7, 2, &"x".repeat(1_500)));
        store.insert(make_entry(9, 3, "flush"));
        // Exact lookup for gen 1 still succeeds.
        assert!(matches!(
            store.lookup_why(7, Some(1)),
            AbandonedLookup::Found(r) if r.issued.turn == 1
        ));
        // Unqualified lookup must report Expired for newer gen 2, never stale gen 1.
        assert!(matches!(
            store.lookup_why(7, None),
            AbandonedLookup::Expired(e) if e.ticket == 7
        ));
        // Exact lookup for oversized gen 2 also reports exact (uncertain: false) Expired
        // and retains exact reference existence.
        assert!(matches!(
            store.lookup_why(7, Some(2)),
            AbandonedLookup::Expired(e) if e.ticket == 7 && e.generation == Some(2) && !e.uncertain
        ));
        assert!(store.has_reference(7, 2));
    }

    #[test]
    fn duplicate_pair_in_unreadable_newer_segment_returns_spill_unreadable() {
        for oversized_replacement in [false, true] {
            let e7 = make_entry(7, 1, &"a".repeat(250));
            let e8 = make_entry(8, 1, &"s".repeat(200));
            let l7 = serde_json::to_vec(&(&e7.capability, Some(&e7.why), 1u64))
                .unwrap()
                .len() as u64
                + 1;
            let l8 = serde_json::to_vec(&(&e8.capability, Some(&e8.why), 2u64))
                .unwrap()
                .len() as u64
                + 1;
            let half_cap = l7 + l8 + 4;
            let mut store = AbandonedStore::new(1, half_cap * 2);
            // Spill (ticket 7, gen 1) and (ticket 8, gen 1) into segment 0 (4 bytes spare).
            store.insert(e7);
            store.insert(e8);
            assert_eq!(store.active_segment, 0);
            assert_eq!(store.segments[0].count, 1);
            // Reinsert the SAME (ticket 7, gen 1): evicts (8, 1) into segment 0 (filling it),
            // then flushing (7, 1) forces its replacement (or oversized tombstone) into segment 1.
            let replacement = if oversized_replacement {
                make_entry(7, 1, &"z".repeat((half_cap as usize) + 200))
            } else {
                make_entry(7, 1, &"b".repeat(250))
            };
            store.insert(replacement);
            store.insert(make_entry(9, 1, "flush"));
            assert_eq!(store.active_segment, 1);
            assert_eq!(store.segments[0].count, 2);
            assert_eq!(store.segments[1].count, 1);

            // Corrupt/remove the newer segment holding the superseding (7, 1) entry.
            let spill = store.spill.as_ref().unwrap();
            let newer_name = AbandonedStore::segment_name(store.active_segment);
            unlinkat(&spill.dir_fd, newer_name, AtFlags::empty()).unwrap();

            // Qualified lookup for (7, 1) must NOT silently return the stale record from segment 0.
            assert_eq!(
                store.lookup_why(7, Some(1)),
                AbandonedLookup::SpillUnreadable,
                "oversized_replacement={oversized_replacement}"
            );
            // Unrelated intact pair in segment 0 not present in segment 1 remains readable.
            assert!(matches!(
                store.lookup_why(8, Some(1)),
                AbandonedLookup::Found(_)
            ));
        }
    }

    #[test]
    fn oversized_or_tampered_spill_segment_is_rejected_without_unbounded_read() {
        let mut store = AbandonedStore::new(1, 4_000);
        store.insert(make_entry(11, 1, "first"));
        store.insert(make_entry(12, 1, "second"));
        assert_eq!(store.segments[0].count, 1);
        let spill = store.spill.as_ref().unwrap();
        let path = spill.path.join(AbandonedStore::segment_name(0));
        let mut f = fs::OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(b"extra-tampered-bytes\n").unwrap();
        assert_eq!(
            store.lookup_why(11, Some(1)),
            AbandonedLookup::SpillUnreadable
        );
    }
}
