//! Outer-app bridge from `exact_game_durable::Store` to `exact_store_api::Store` (LLP 1183.021).
//!
//! Keeps `game/` and root `Cargo.toml` strictly independent while allowing outer
//! Exact 3 apps to store game saves, multi-slot profiles, and LLP 1183.019
//! incremental autosave blobs inside any `exact_store_api::Store` implementation.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;

use exact_collection_api::RecordEdit;
use exact_game_durable::{valid_name, Refusal as DurableRefusal, Store as DurableStore};
use exact_store_api::{
    Batch, Bound, Durability, Operation, Range, Refusal as StoreRefusal, Store as ByteStore,
    ENTRY_HEADER_BYTES, MAX_BATCH_BYTES, RESERVED_PREFIX,
};

/// Manifest wire version.
const MANIFEST_VERSION: u8 = 1;
/// Fixed 34-byte manifest payload:
/// `[ver: u8, mode: u8, gen: u64, total_len: u64, part_count: u32, digest64: u64, reserved: u32]`.
const MANIFEST_BYTES: usize = 34;
/// Multi-part chunk size (2 MiB, well below `MAX_BATCH_BYTES = 4 MiB`).
const PART_BYTES: usize = 2 * 1024 * 1024;
/// Canonical 64-bit FNV-1a offset basis.
const FNV1A_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
/// Canonical 64-bit FNV-1a prime.
const FNV1A_PRIME: u64 = 0x0000_0100_0000_01b3;

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash = FNV1A_OFFSET;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(FNV1A_PRIME);
    }
    hash
}

fn map_store_refusal(err: StoreRefusal, size: usize) -> DurableRefusal {
    match err {
        StoreRefusal::Full | StoreRefusal::BatchOutOfBounds => DurableRefusal::Quota { size },
        StoreRefusal::KeyOutOfBounds { .. } | StoreRefusal::ReservedKey => DurableRefusal::Name,
        StoreRefusal::Busy
        | StoreRefusal::Superseded { .. }
        | StoreRefusal::HostFailure(_)
        | StoreRefusal::NotAByteStore
        | StoreRefusal::UnsupportedFormat { .. }
        | StoreRefusal::CannotRecover(_) => DurableRefusal::Unavailable,
        #[cfg(not(target_arch = "wasm32"))]
        StoreRefusal::AccessDenied(_)
        | StoreRefusal::DifferentStoreKind { .. }
        | StoreRefusal::DifferentPartition => DurableRefusal::Unavailable,
    }
}

fn validate_namespace(namespace: &str) -> Result<(), DurableRefusal> {
    valid_name(namespace)?;
    if namespace.contains('/') {
        return Err(DurableRefusal::Name);
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Manifest {
    mode: u8,
    generation: u64,
    total_len: u64,
    part_count: u32,
    digest64: u64,
}

impl Manifest {
    fn encode(self) -> Vec<u8> {
        let mut out = Vec::with_capacity(MANIFEST_BYTES);
        out.push(MANIFEST_VERSION);
        out.push(self.mode);
        out.extend_from_slice(&self.generation.to_le_bytes());
        out.extend_from_slice(&self.total_len.to_le_bytes());
        out.extend_from_slice(&self.part_count.to_le_bytes());
        out.extend_from_slice(&self.digest64.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        debug_assert_eq!(out.len(), MANIFEST_BYTES);
        out
    }

    fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != MANIFEST_BYTES {
            return None;
        }
        let ver = bytes[0];
        let mode = bytes[1];
        if ver != MANIFEST_VERSION || mode > 1 {
            return None;
        }
        let generation = u64::from_le_bytes(bytes[2..10].try_into().ok()?);
        let total_len = u64::from_le_bytes(bytes[10..18].try_into().ok()?);
        let part_count = u32::from_le_bytes(bytes[18..22].try_into().ok()?);
        let digest64 = u64::from_le_bytes(bytes[22..30].try_into().ok()?);
        let reserved = u32::from_le_bytes(bytes[30..34].try_into().ok()?);
        if reserved != 0 {
            return None;
        }
        Some(Self {
            mode,
            generation,
            total_len,
            part_count,
            digest64,
        })
    }
}

/// Exclusive serialized adapter exposing an `exact_store_api::Store` namespace
/// as an `exact_game_durable::Store` (LLP 1183.021 B2).
pub struct ByteStoreAdapter<S: ByteStore> {
    store: S,
    namespace: String,
    next_gen: u64,
    uncertain: bool,
}

impl<S: ByteStore> ByteStoreAdapter<S> {
    /// Opens a single-segment `namespace` over `store`, seeding the monotonic
    /// part generation strictly above every existing manifest and data part.
    pub fn new(store: S, namespace: impl Into<String>) -> Result<Self, DurableRefusal> {
        let namespace = namespace.into();
        validate_namespace(&namespace)?;
        let mut adapter = Self {
            store,
            namespace,
            next_gen: 1,
            uncertain: false,
        };
        debug_assert!(!adapter.manifest_prefix().starts_with(RESERVED_PREFIX));
        adapter.seed_next_gen()?;
        Ok(adapter)
    }

    /// Returns whether a prior `Store::commit` failed and left this handle fenced.
    /// When `true`, the host must reopen the underlying store, construct a fresh
    /// adapter, and call [`Self::sweep_orphans`] before retrying writes.
    pub fn is_uncertain(&self) -> bool {
        self.uncertain
    }

    /// Borrows the underlying byte store.
    pub fn store(&self) -> &S {
        &self.store
    }

    /// Releases and returns the underlying byte store.
    pub fn into_inner(self) -> S {
        self.store
    }

    /// Removes every unreferenced data part under this namespace (such as parts
    /// staged before a crash or failed commit) and advances `next_gen` past all
    /// observed generations. Returns the number of orphan parts deleted.
    pub fn sweep_orphans(&mut self) -> Result<usize, DurableRefusal> {
        if self.uncertain {
            return Err(DurableRefusal::Unavailable);
        }
        let mut active: BTreeMap<String, u64> = BTreeMap::new();
        let mut max_gen: u64 = self.next_gen.saturating_sub(1);

        let m_lo = self.manifest_prefix();
        let m_hi = self.manifest_upper();
        let mut decode_err = false;
        self.store
            .range(
                Range {
                    lo: Bound::Included(&m_lo),
                    hi: Bound::Excluded(&m_hi),
                    limit: usize::MAX,
                    reverse: false,
                },
                &mut |key, val| {
                    if let Some(name_bytes) = key.strip_prefix(m_lo.as_slice()) {
                        if let Ok(name) = std::str::from_utf8(name_bytes) {
                            if let Some(m) = Manifest::decode(val) {
                                max_gen = max_gen.max(m.generation);
                                active.insert(name.to_owned(), m.generation);
                            } else {
                                decode_err = true;
                            }
                        }
                    }
                    true
                },
            )
            .map_err(|e| map_store_refusal(e, 0))?;
        if decode_err {
            return Err(DurableRefusal::Unavailable);
        }

        let d_lo = self.data_prefix();
        let d_hi = self.data_upper();
        let mut orphans: Vec<Vec<u8>> = Vec::new();
        self.store
            .range(
                Range {
                    lo: Bound::Included(&d_lo),
                    hi: Bound::Excluded(&d_hi),
                    limit: usize::MAX,
                    reverse: false,
                },
                &mut |key, _| {
                    if let Some((name, gen)) = parse_part_key(&d_lo, key) {
                        max_gen = max_gen.max(gen);
                        if active.get(name) != Some(&gen) {
                            orphans.push(key.to_vec());
                        }
                    } else {
                        orphans.push(key.to_vec());
                    }
                    true
                },
            )
            .map_err(|e| map_store_refusal(e, 0))?;

        self.next_gen = max_gen.checked_add(1).ok_or(DurableRefusal::Unavailable)?;
        let count = orphans.len();
        self.delete_keys_bounded(orphans)?;
        Ok(count)
    }

    fn seed_next_gen(&mut self) -> Result<(), DurableRefusal> {
        let mut max_gen: u64 = 0;

        let m_lo = self.manifest_prefix();
        let m_hi = self.manifest_upper();
        self.store
            .range(
                Range {
                    lo: Bound::Included(&m_lo),
                    hi: Bound::Excluded(&m_hi),
                    limit: usize::MAX,
                    reverse: false,
                },
                &mut |_, val| {
                    if let Some(m) = Manifest::decode(val) {
                        max_gen = max_gen.max(m.generation);
                    }
                    true
                },
            )
            .map_err(|e| map_store_refusal(e, 0))?;

        let d_lo = self.data_prefix();
        let d_hi = self.data_upper();
        self.store
            .range(
                Range {
                    lo: Bound::Included(&d_lo),
                    hi: Bound::Excluded(&d_hi),
                    limit: usize::MAX,
                    reverse: false,
                },
                &mut |key, _| {
                    if let Some((_, gen)) = parse_part_key(&d_lo, key) {
                        max_gen = max_gen.max(gen);
                    }
                    true
                },
            )
            .map_err(|e| map_store_refusal(e, 0))?;

        self.next_gen = max_gen.checked_add(1).ok_or(DurableRefusal::Unavailable)?;
        Ok(())
    }

    fn manifest_prefix(&self) -> Vec<u8> {
        format!("g/{}/m/", self.namespace).into_bytes()
    }

    fn manifest_upper(&self) -> Vec<u8> {
        format!("g/{}/m0", self.namespace).into_bytes()
    }

    fn data_prefix(&self) -> Vec<u8> {
        format!("g/{}/d/", self.namespace).into_bytes()
    }

    fn data_upper(&self) -> Vec<u8> {
        format!("g/{}/d0", self.namespace).into_bytes()
    }

    fn manifest_key(&self, name: &str) -> Vec<u8> {
        format!("g/{}/m/{name}", self.namespace).into_bytes()
    }

    fn blob_data_prefix(&self, name: &str) -> Vec<u8> {
        format!("g/{}/d/{name}/", self.namespace).into_bytes()
    }

    fn blob_data_upper(&self, name: &str) -> Vec<u8> {
        format!("g/{}/d/{name}0", self.namespace).into_bytes()
    }

    fn part_key(&self, name: &str, generation: u64, idx: u32) -> Vec<u8> {
        format!("g/{}/d/{name}/{generation:016x}/{idx:08x}", self.namespace).into_bytes()
    }

    fn commit_strict(&mut self, batch: &Batch, size: usize) -> Result<(), DurableRefusal> {
        if let Err(err) = self.store.commit(batch, Durability::Strict) {
            self.uncertain = true;
            return Err(map_store_refusal(err, size));
        }
        Ok(())
    }

    fn delete_keys_bounded(&mut self, keys: Vec<Vec<u8>>) -> Result<(), DurableRefusal> {
        if keys.is_empty() {
            return Ok(());
        }
        let mut ops: Vec<Operation> = Vec::new();
        let mut charge: usize = 0;
        for key in keys {
            let entry_charge = ENTRY_HEADER_BYTES + key.len();
            if !ops.is_empty() && charge.saturating_add(entry_charge) > MAX_BATCH_BYTES {
                let batch = Batch::new(std::mem::take(&mut ops))
                    .map_err(|e| map_store_refusal(e, charge))?;
                self.commit_strict(&batch, charge)?;
                charge = 0;
            }
            charge = charge.saturating_add(entry_charge);
            ops.push(Operation::Delete(key));
        }
        if !ops.is_empty() {
            let batch = Batch::new(ops).map_err(|e| map_store_refusal(e, charge))?;
            self.commit_strict(&batch, charge)?;
        }
        Ok(())
    }

    fn cleanup_blob_parts_except(&mut self, name: &str, keep_gen: Option<u64>) {
        let lo = self.blob_data_prefix(name);
        let hi = self.blob_data_upper(name);
        let d_prefix = self.data_prefix();
        let mut stale: Vec<Vec<u8>> = Vec::new();
        let scan = self.store.range(
            Range {
                lo: Bound::Included(&lo),
                hi: Bound::Excluded(&hi),
                limit: usize::MAX,
                reverse: false,
            },
            &mut |key, _| {
                let keep = keep_gen.is_some_and(|active| {
                    parse_part_key(&d_prefix, key).is_some_and(|(_, gen)| gen == active)
                });
                if !keep {
                    stale.push(key.to_vec());
                }
                true
            },
        );
        if scan.is_ok() {
            let _ = self.delete_keys_bounded(stale);
        }
    }
}

fn parse_part_key<'a>(data_prefix: &[u8], key: &'a [u8]) -> Option<(&'a str, u64)> {
    let rest = key.strip_prefix(data_prefix)?;
    let rest_str = std::str::from_utf8(rest).ok()?;
    let mut parts = rest_str.split('/');
    let name = parts.next()?;
    let gen_hex = parts.next()?;
    let idx_hex = parts.next()?;
    if parts.next().is_some() || gen_hex.len() != 16 || idx_hex.len() != 8 {
        return None;
    }
    let gen = u64::from_str_radix(gen_hex, 16).ok()?;
    let _idx = u32::from_str_radix(idx_hex, 16).ok()?;
    Some((name, gen))
}

impl<S: ByteStore> DurableStore for ByteStoreAdapter<S> {
    fn put(&mut self, name: &str, bytes: &[u8]) -> Result<(), DurableRefusal> {
        valid_name(name)?;
        if self.uncertain {
            return Err(DurableRefusal::Unavailable);
        }
        let generation = self.next_gen;
        self.next_gen = self
            .next_gen
            .checked_add(1)
            .ok_or(DurableRefusal::Unavailable)?;

        let total_len =
            u64::try_from(bytes.len()).map_err(|_| DurableRefusal::Quota { size: bytes.len() })?;
        let digest64 = fnv1a_64(bytes);
        let manifest_key = self.manifest_key(name);
        let part0_key = self.part_key(name, generation, 0);

        let single_charge = (ENTRY_HEADER_BYTES + part0_key.len())
            .saturating_add(bytes.len())
            .saturating_add(ENTRY_HEADER_BYTES + manifest_key.len() + MANIFEST_BYTES);

        if single_charge <= MAX_BATCH_BYTES {
            let manifest = Manifest {
                mode: 0,
                generation,
                total_len,
                part_count: 1,
                digest64,
            }
            .encode();
            let batch = Batch::new([
                Operation::Put(part0_key, bytes.to_vec()),
                Operation::Put(manifest_key, manifest),
            ])
            .map_err(|e| map_store_refusal(e, bytes.len()))?;
            self.commit_strict(&batch, bytes.len())?;
        } else {
            let chunks: Vec<&[u8]> = bytes.chunks(PART_BYTES).collect();
            let part_count = u32::try_from(chunks.len())
                .map_err(|_| DurableRefusal::Quota { size: bytes.len() })?;
            for (idx, chunk) in chunks.into_iter().enumerate() {
                let pkey = self.part_key(name, generation, idx as u32);
                let batch = Batch::new([Operation::Put(pkey, chunk.to_vec())])
                    .map_err(|e| map_store_refusal(e, bytes.len()))?;
                self.commit_strict(&batch, bytes.len())?;
            }
            let manifest = Manifest {
                mode: 1,
                generation,
                total_len,
                part_count,
                digest64,
            }
            .encode();
            let batch = Batch::new([Operation::Put(manifest_key, manifest)])
                .map_err(|e| map_store_refusal(e, bytes.len()))?;
            self.commit_strict(&batch, bytes.len())?;
        }

        // Cleanup of superseded/orphan parts must not fail an already-committed put.
        self.cleanup_blob_parts_except(name, Some(generation));
        Ok(())
    }

    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, DurableRefusal> {
        valid_name(name)?;
        let manifest_key = self.manifest_key(name);
        let Some(raw) = self
            .store
            .get(&manifest_key)
            .map_err(|e| map_store_refusal(e, 0))?
        else {
            return Ok(None);
        };
        let manifest = Manifest::decode(&raw).ok_or(DurableRefusal::Unavailable)?;
        let expected_len =
            usize::try_from(manifest.total_len).map_err(|_| DurableRefusal::Unavailable)?;

        let part_keys: Vec<Vec<u8>> = (0..manifest.part_count)
            .map(|idx| self.part_key(name, manifest.generation, idx))
            .collect();
        let key_refs: Vec<&[u8]> = part_keys.iter().map(Vec::as_slice).collect();
        let parts = self
            .store
            .get_many(&key_refs)
            .map_err(|e| map_store_refusal(e, expected_len))?;
        if parts.len() != part_keys.len() {
            return Err(DurableRefusal::Unavailable);
        }

        let mut out = Vec::with_capacity(expected_len);
        for part in parts {
            let Some(chunk) = part else {
                return Err(DurableRefusal::Unavailable);
            };
            out.extend_from_slice(&chunk);
        }
        if out.len() != expected_len || fnv1a_64(&out) != manifest.digest64 {
            return Err(DurableRefusal::Unavailable);
        }
        Ok(Some(out))
    }

    fn drop(&mut self, name: &str) -> Result<(), DurableRefusal> {
        valid_name(name)?;
        if self.uncertain {
            return Err(DurableRefusal::Unavailable);
        }
        let manifest_key = self.manifest_key(name);
        let batch =
            Batch::new([Operation::Delete(manifest_key)]).map_err(|e| map_store_refusal(e, 0))?;
        self.commit_strict(&batch, 0)?;
        self.cleanup_blob_parts_except(name, None);
        Ok(())
    }

    fn names(&self) -> Result<Vec<String>, DurableRefusal> {
        let lo = self.manifest_prefix();
        let hi = self.manifest_upper();
        let mut out = Vec::new();
        self.store
            .range(
                Range {
                    lo: Bound::Included(&lo),
                    hi: Bound::Excluded(&hi),
                    limit: usize::MAX,
                    reverse: false,
                },
                &mut |key, _| {
                    if let Some(rest) = key.strip_prefix(lo.as_slice()) {
                        if let Ok(name) = std::str::from_utf8(rest) {
                            if valid_name(name).is_ok() {
                                out.push(name.to_owned());
                            }
                        }
                    }
                    true
                },
            )
            .map_err(|e| map_store_refusal(e, 0))?;
        Ok(out)
    }
}

/// Slot metadata summary for outer-app save lists stored in an `exact_collection`
/// source record (LLP 1183.021 B3).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SlotSummary {
    pub slot: String,
    pub logic_id: u64,
    pub content_id: u64,
    pub tick: u64,
    pub world_hash: u64,
    pub bytes_len: u64,
    pub updated_seq: u64,
}

const SLOT_SUMMARY_VERSION: u8 = 1;
const SLOT_SUMMARY_FIXED_TAIL: usize = 6 * 8;

impl SlotSummary {
    /// Encodes the summary in canonical little-endian wire format.
    pub fn encode(&self) -> Result<Vec<u8>, DurableRefusal> {
        valid_name(&self.slot)?;
        let slot_bytes = self.slot.as_bytes();
        let slot_len = u16::try_from(slot_bytes.len()).map_err(|_| DurableRefusal::Name)?;
        let mut out = Vec::with_capacity(1 + 2 + slot_bytes.len() + SLOT_SUMMARY_FIXED_TAIL);
        out.push(SLOT_SUMMARY_VERSION);
        out.extend_from_slice(&slot_len.to_le_bytes());
        out.extend_from_slice(slot_bytes);
        out.extend_from_slice(&self.logic_id.to_le_bytes());
        out.extend_from_slice(&self.content_id.to_le_bytes());
        out.extend_from_slice(&self.tick.to_le_bytes());
        out.extend_from_slice(&self.world_hash.to_le_bytes());
        out.extend_from_slice(&self.bytes_len.to_le_bytes());
        out.extend_from_slice(&self.updated_seq.to_le_bytes());
        Ok(out)
    }

    /// Decodes a canonical little-endian slot summary.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < 3 || bytes[0] != SLOT_SUMMARY_VERSION {
            return None;
        }
        let slot_len = usize::from(u16::from_le_bytes([bytes[1], bytes[2]]));
        let tail_start = 3 + slot_len;
        if bytes.len() != tail_start + SLOT_SUMMARY_FIXED_TAIL {
            return None;
        }
        let slot = std::str::from_utf8(&bytes[3..tail_start]).ok()?.to_owned();
        if valid_name(&slot).is_err() {
            return None;
        }
        let tail = &bytes[tail_start..];
        let read_u64 = |i: usize| u64::from_le_bytes(tail[i..i + 8].try_into().unwrap());
        Some(Self {
            slot,
            logic_id: read_u64(0),
            content_id: read_u64(8),
            tick: read_u64(16),
            world_hash: read_u64(24),
            bytes_len: read_u64(32),
            updated_seq: read_u64(40),
        })
    }
}

/// Owned encoded named-record buffer producing borrowed [`RecordEdit`] values for
/// `exact_collection::SourceGrant::apply_with_records`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SlotRecord {
    pub name: Vec<u8>,
    pub value: Vec<u8>,
}

impl SlotRecord {
    /// Returns a `RecordEdit::Put` borrowing this record's validated name and payload.
    pub fn as_put(&self) -> RecordEdit<'_> {
        RecordEdit::Put {
            name: &self.name,
            value: &self.value,
        }
    }

    /// Returns a `RecordEdit::Delete` borrowing this record's validated name.
    pub fn as_delete(&self) -> RecordEdit<'_> {
        RecordEdit::Delete { name: &self.name }
    }
}

/// Builds a validated `SlotRecord` (`g/<app>/slot/<slot>`) that an outer app can
/// stage into `SourceGrant::apply_with_records` via [`SlotRecord::as_put`] (LLP 1183.021 B3).
pub fn slot_record_edit(app: &str, summary: &SlotSummary) -> Result<SlotRecord, DurableRefusal> {
    validate_namespace(app)?;
    let value = summary.encode()?;
    let name = format!("g/{app}/slot/{}", summary.slot).into_bytes();
    Ok(SlotRecord { name, value })
}

#[cfg(test)]
mod tests {
    use super::*;
    use exact_collection::Engine;
    use exact_collection_api::{
        ApplyReply, Batch as CollectionBatch, Descriptor, Durability as CollectionDurability,
        Source, SourceState,
    };
    use exact_game_core::{assemble_autosave, AutosaveTracker, Identity, Sim};
    use exact_store_api::{Space, StoreDirectory};
    use exact_store_memory::Directories as MemoryDirs;
    use exact_store_sqlite::SqliteDirectory;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

    struct TempDir(PathBuf);
    impl TempDir {
        fn new(label: &str) -> Self {
            let id = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "exact-game-ui-bridge-{label}-{}-{id}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn exercise_contract<D: StoreDirectory>(dir: &D, path: &std::path::Path) {
        // Adversarial namespace rejection (slashes, leading dot, empty).
        let (handle, epoch) = dir.open_next(path).unwrap();
        let err = ByteStoreAdapter::new(handle, "app/evil");
        assert!(matches!(err, Err(DurableRefusal::Name)));
        let handle = dir.open(path, epoch).unwrap();
        assert!(matches!(
            ByteStoreAdapter::new(handle, ".hidden"),
            Err(DurableRefusal::Name)
        ));
        let handle = dir.open(path, epoch).unwrap();
        assert!(matches!(
            ByteStoreAdapter::new(handle, ""),
            Err(DurableRefusal::Name)
        ));

        // Put, get, overwrite, drop, names, invalid-name, and namespace isolation.
        let handle = dir.open(path, epoch).unwrap();
        let mut a = ByteStoreAdapter::new(handle, "app").unwrap();
        assert_eq!(a.put("bad/name", b"x"), Err(DurableRefusal::Name));
        assert_eq!(a.get(".dot"), Err(DurableRefusal::Name));
        assert_eq!(a.drop(""), Err(DurableRefusal::Name));

        a.put("slot-1", b"alpha").unwrap();
        a.put("slot-2", b"beta").unwrap();
        a.put("empty", b"").unwrap();
        assert_eq!(
            a.get("slot-1").unwrap().as_deref(),
            Some(b"alpha".as_slice())
        );
        assert_eq!(a.get("empty").unwrap().as_deref(), Some(b"".as_slice()));
        assert_eq!(a.names().unwrap(), vec!["empty", "slot-1", "slot-2"]);

        // Overwrite.
        a.put("slot-1", b"alpha-v2").unwrap();
        assert_eq!(
            a.get("slot-1").unwrap().as_deref(),
            Some(b"alpha-v2".as_slice())
        );

        // Separate namespace `app-2` sharing the same store handle sequentially.
        let inner = a.into_inner();
        let mut b = ByteStoreAdapter::new(inner, "app-2").unwrap();
        assert!(b.names().unwrap().is_empty());
        b.put("slot-1", b"other-ns").unwrap();
        assert_eq!(b.names().unwrap(), vec!["slot-1"]);

        // Drop in `app` must leave `app-2` completely untouched.
        let inner = b.into_inner();
        let mut a2 = ByteStoreAdapter::new(inner, "app").unwrap();
        a2.drop("slot-1").unwrap();
        assert_eq!(a2.get("slot-1").unwrap(), None);
        assert_eq!(a2.names().unwrap(), vec!["empty", "slot-2"]);

        // Close and reopen from directory.
        dir.close(a2.into_inner()).unwrap();
        let reopened = dir.open(path, epoch).unwrap();
        let a3 = ByteStoreAdapter::new(reopened, "app").unwrap();
        assert_eq!(a3.names().unwrap(), vec!["empty", "slot-2"]);
        assert_eq!(
            a3.get("slot-2").unwrap().as_deref(),
            Some(b"beta".as_slice())
        );

        let b2 = ByteStoreAdapter::new(a3.into_inner(), "app-2").unwrap();
        assert_eq!(b2.names().unwrap(), vec!["slot-1"]);
        assert_eq!(
            b2.get("slot-1").unwrap().as_deref(),
            Some(b"other-ns".as_slice())
        );
        dir.close(b2.into_inner()).unwrap();
    }

    #[test]
    fn durable_adapter_contract_parity() {
        let mem = MemoryDirs::default();
        exercise_contract(&mem, std::path::Path::new("mem-parity"));

        let tmp = TempDir::new("parity");
        exercise_contract(&SqliteDirectory, &tmp.0);
    }

    /// Fault-injecting wrapper around `exact_store_api::Store` that fails the Nth commit.
    struct FailOnCommit<S> {
        inner: S,
        commits_seen: usize,
        fail_at: Option<usize>,
    }

    impl<S: ByteStore> ByteStore for FailOnCommit<S> {
        fn opened_durable(&self) -> bool {
            self.inner.opened_durable()
        }
        fn get(&self, key: &[u8]) -> Result<Option<exact_store_api::Value>, StoreRefusal> {
            self.inner.get(key)
        }
        fn get_many(
            &self,
            keys: &[&[u8]],
        ) -> Result<Vec<Option<exact_store_api::Value>>, StoreRefusal> {
            self.inner.get_many(keys)
        }
        fn range(
            &self,
            range: Range<'_>,
            visit: &mut dyn FnMut(&[u8], &[u8]) -> bool,
        ) -> Result<(), StoreRefusal> {
            self.inner.range(range, visit)
        }
        fn commit(&mut self, batch: &Batch, durability: Durability) -> Result<(), StoreRefusal> {
            let idx = self.commits_seen;
            self.commits_seen += 1;
            if self.fail_at == Some(idx) {
                return Err(StoreRefusal::HostFailure(
                    "seeded pre-manifest failure".into(),
                ));
            }
            self.inner.commit(batch, durability)
        }
        fn maintain(&mut self) -> Result<bool, StoreRefusal> {
            self.inner.maintain()
        }
        fn space(&self) -> Result<Space, StoreRefusal> {
            self.inner.space()
        }
    }

    fn count_data_parts<S: ByteStore>(store: &S, namespace: &str) -> usize {
        let lo = format!("g/{namespace}/d/").into_bytes();
        let hi = format!("g/{namespace}/d0").into_bytes();
        let mut count = 0usize;
        store
            .range(
                Range {
                    lo: Bound::Included(&lo),
                    hi: Bound::Excluded(&hi),
                    limit: usize::MAX,
                    reverse: false,
                },
                &mut |_, _| {
                    count += 1;
                    true
                },
            )
            .unwrap();
        count
    }

    #[test]
    fn large_blob_chunking_and_orphan_sweep() {
        let mem = MemoryDirs::default();
        let path = std::path::Path::new("large-blob");
        let (handle, epoch) = mem.open_next(path).unwrap();

        let blob_5_5: Vec<u8> = (0..5_500_000usize)
            .map(|i| ((i * 31 + 7) & 0xff) as u8)
            .collect();
        let blob_6_0: Vec<u8> = (0..6_000_000usize)
            .map(|i| ((i * 17 + 3) & 0xff) as u8)
            .collect();

        // 1. Put 5.5 MiB blob (3 parts of 2 MiB) -> exact round-trip.
        let mut adapter = ByteStoreAdapter::new(handle, "saves").unwrap();
        adapter.put("big", &blob_5_5).unwrap();
        assert_eq!(
            adapter.get("big").unwrap().as_deref(),
            Some(blob_5_5.as_slice())
        );
        assert_eq!(count_data_parts(adapter.store(), "saves"), 3);

        // 2. Overwrite with 6.0 MiB blob (3 parts) -> all old parts deleted.
        adapter.put("big", &blob_6_0).unwrap();
        assert_eq!(
            adapter.get("big").unwrap().as_deref(),
            Some(blob_6_0.as_slice())
        );
        assert_eq!(count_data_parts(adapter.store(), "saves"), 3);

        // Restore 5.5 MiB blob, then inject a pre-manifest failure on a 6.0 MiB overwrite:
        // commits 0, 1, 2 write the 3 data parts; commit 3 is the manifest swap -> FAIL!
        adapter.put("big", &blob_5_5).unwrap();
        let raw = adapter.into_inner();
        let faulty = FailOnCommit {
            inner: raw,
            commits_seen: 0,
            fail_at: Some(3),
        };
        let mut faulty_adapter = ByteStoreAdapter::new(faulty, "saves").unwrap();
        let err = faulty_adapter.put("big", &blob_6_0);
        assert_eq!(err, Err(DurableRefusal::Unavailable));
        assert!(faulty_adapter.is_uncertain());
        // Subsequent puts on the fenced handle are refused immediately.
        assert_eq!(
            faulty_adapter.put("other", b"hi"),
            Err(DurableRefusal::Unavailable)
        );

        // Reopen, verify previous 5.5 MiB blob survived intact, and sweep the 3 staged orphan parts!
        mem.close(faulty_adapter.into_inner().inner).unwrap();
        let reopened = mem.open(path, epoch).unwrap();
        let mut clean = ByteStoreAdapter::new(reopened, "saves").unwrap();
        assert_eq!(
            clean.get("big").unwrap().as_deref(),
            Some(blob_5_5.as_slice())
        );
        assert_eq!(count_data_parts(clean.store(), "saves"), 6);
        let swept = clean.sweep_orphans().unwrap();
        assert_eq!(swept, 3);
        assert_eq!(count_data_parts(clean.store(), "saves"), 3);
        assert_eq!(
            clean.get("big").unwrap().as_deref(),
            Some(blob_5_5.as_slice())
        );
    }

    #[test]
    fn incremental_autosave_over_sqlite_adapter() {
        let tmp = TempDir::new("autosave-sqlite");
        let (handle, epoch) = SqliteDirectory.open_next(&tmp.0).unwrap();
        let mut store = ByteStoreAdapter::new(handle, "drift-autosave").unwrap();

        let mut sim = Sim::new::<exact_game_drift::Drift>(
            exact_game_drift::Args::default(),
            42,
            Identity::default(),
        )
        .unwrap();
        sim.step(5);

        let mut tracker = AutosaveTracker::new("slot-a").unwrap();
        let d0 = tracker.capture_delta(&sim);
        tracker.commit(&mut store, d0).unwrap();
        for _ in 0..4 {
            sim.step(3);
            let delta = tracker.capture_delta(&sim);
            tracker.commit(&mut store, delta).unwrap();
        }
        let expected_hash = sim.hash();
        let expected_save = sim.save();

        // Close SQLite completely and reopen from disk.
        SqliteDirectory.close(store.into_inner()).unwrap();
        let reopened = SqliteDirectory.open(&tmp.0, epoch).unwrap();
        let mut reopened_store = ByteStoreAdapter::new(reopened, "drift-autosave").unwrap();
        assert_eq!(reopened_store.sweep_orphans().unwrap(), 0);

        let assembled = assemble_autosave(&reopened_store, "slot-a").unwrap();
        assert_eq!(assembled, expected_save);
        let loaded = Sim::load::<exact_game_drift::Drift>(&assembled).unwrap();
        assert_eq!(loaded.hash(), expected_hash);
        SqliteDirectory.close(reopened_store.into_inner()).unwrap();
    }

    #[test]
    fn slot_summary_collection_record_edit() {
        let summary = SlotSummary {
            slot: "slot-1".into(),
            logic_id: 0x1122_3344_5566_7788,
            content_id: 0x99aa_bbcc_ddee_ff00,
            tick: 1234,
            world_hash: 0xdead_beef_cafe_babe,
            bytes_len: 65_536,
            updated_seq: 9,
        };
        let encoded_rec = slot_record_edit("plant-life", &summary).unwrap();
        assert_eq!(encoded_rec.name, b"g/plant-life/slot/slot-1");
        assert_eq!(
            SlotSummary::decode(&encoded_rec.value),
            Some(summary.clone())
        );

        // Stage into an exact_collection SourceGrant via apply_with_records and read back.
        let sources = [Source {
            id: 1,
            collections: &[],
        }];
        let schema = Descriptor {
            sources: &sources,
            collections: &[],
        };
        let mem = MemoryDirs::default();
        let (handle, _) = mem.open_next(std::path::Path::new("col-slot")).unwrap();
        let mut engine = Engine::new(&schema, handle).unwrap();
        let batch = CollectionBatch {
            source: 1,
            seq: 1,
            state: SourceState::Keep,
            durability: CollectionDurability::Strict,
            deltas: Vec::new(),
        };
        let reply = engine
            .source_grant_for(1, 1)
            .apply_with_records(&batch, &[encoded_rec.as_put()]);
        assert!(matches!(reply, ApplyReply::Accepted(_)));

        let reader = engine.source_read_grant(1, 1);
        let got = reader.record(&encoded_rec.name).unwrap().unwrap();
        assert_eq!(SlotSummary::decode(&got), Some(summary.clone()));

        let mut listed = Vec::new();
        reader
            .records(b"g/plant-life/slot/", None, 16, &mut |name, val| {
                listed.push((name.to_vec(), SlotSummary::decode(val).unwrap()));
                true
            })
            .unwrap();
        assert_eq!(listed, vec![(encoded_rec.name, summary)]);
    }

    #[test]
    fn workspace_boundary_and_dev_only_sqlite() {
        let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let root_toml = std::fs::read_to_string(manifest_dir.join("../../Cargo.toml")).unwrap();
        let game_toml = std::fs::read_to_string(manifest_dir.join("../Cargo.toml")).unwrap();
        let ui_toml = std::fs::read_to_string(manifest_dir.join("Cargo.toml")).unwrap();

        assert!(
            !root_toml.contains("exact-game-"),
            "root Cargo.toml must not depend on game/ crates"
        );
        assert!(
            !game_toml.contains("exact-store-") && !game_toml.contains("exact-collection"),
            "game/Cargo.toml must not depend on root store/ crates"
        );
        // exact-store-sqlite must appear only under [dev-dependencies] in game/native-ui/Cargo.toml.
        let (deps_part, dev_part) = ui_toml
            .split_once("[dev-dependencies]")
            .expect("[dev-dependencies] section present");
        assert!(
            !deps_part.contains("exact-store-sqlite"),
            "exact-store-sqlite must not be in shipping [dependencies]"
        );
        assert!(dev_part.contains("exact-store-sqlite"));
    }
}
