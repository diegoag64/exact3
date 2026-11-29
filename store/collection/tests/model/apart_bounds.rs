//! Validate the one-field bound before running the sequences that could stall a remove or
//! reclaim. One field apart at the largest key is reclaimed at a fixed allowance and removed.

use crate::fixture::*;
use exact_collection::Engine;
use exact_collection_api::*;
use exact_store_api::{
    Batch as WriteBatch, Durability as Flush, Range, Refusal as StoreError, Space, Store,
    ENTRY_HEADER_BYTES, MAX_KEY_BYTES,
};
use std::cell::Cell;

/// The store's delete-only reservation and log record header (LLP 1172.026.005 §6).
const DELETE_RECORD: usize = 4_096;
const RECORD_HEADER: usize = 32;

pub fn bound_from_store_constants() -> usize {
    // Order key, record key and each field key, charged at the largest legal key.
    let mut most = 0;
    while RECORD_HEADER + (3 + most) * (ENTRY_HEADER_BYTES + MAX_KEY_BYTES) <= DELETE_RECORD {
        most += 1;
    }
    most
}

fn wide(apart: usize) -> &'static Descriptor<'static> {
    let mut fields = vec![Field {
        number: 1,
        scalar: Scalar::Text,
        nullable: false,
        apart: None,
    }];
    fields.extend((0..apart).map(|at| Field {
        number: 2 + at as u32,
        scalar: Scalar::Bytes,
        nullable: true,
        apart: APART,
    }));
    let collections = vec![Collection {
        id: MESSAGES,
        holding: Holding::Windowed,
        shape: 9,
        version: 1,
        fields: Vec::leak(fields),
        primary: &[1],
        order: &[],
        prefix_len: 0,
    }];
    Box::leak(Box::new(Descriptor {
        sources: &[Source {
            id: CHAT,
            collections: &[MESSAGES],
        }],
        collections: Vec::leak(collections),
    }))
}

fn wide_row(id: usize, apart: usize, key_bytes: usize) -> Row {
    let mut text = format!("{id:04}");
    text.extend(std::iter::repeat_n('k', key_bytes - 4));
    let mut fields = vec![Value::Text(text)];
    fields.extend((0..apart).map(|_| Value::Null));
    Row {
        shape: 9,
        version: 1,
        fields,
    }
}

/// Refuses every batch with a put once full, and a delete-only batch whose log record passes
/// the reservation, as the native store does at a fixed allowance.
struct Allowance<S> {
    inner: S,
    full: Cell<bool>,
    deleted: Cell<usize>,
}

impl<S: Store> Store for Allowance<S> {
    fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>, StoreError> {
        self.inner.get(key)
    }
    fn get_many(&self, keys: &[&[u8]]) -> Result<Vec<Option<Vec<u8>>>, StoreError> {
        self.inner.get_many(keys)
    }
    fn range(
        &self,
        range: Range<'_>,
        visit: &mut dyn FnMut(&[u8], &[u8]) -> bool,
    ) -> Result<(), StoreError> {
        self.inner.range(range, visit)
    }
    fn commit(&mut self, batch: &WriteBatch, mode: Flush) -> Result<(), StoreError> {
        if self.full.get() {
            let puts = batch.entries().any(|(_, value)| value.is_some());
            let bytes: usize = RECORD_HEADER
                + batch
                    .entries()
                    .map(|(key, _)| ENTRY_HEADER_BYTES + key.len())
                    .sum::<usize>();
            if puts || bytes > DELETE_RECORD {
                return Err(StoreError::Full);
            }
            self.deleted
                .set(self.deleted.get() + batch.entries().count());
        }
        self.inner.commit(batch, mode)
    }
    fn maintain(&mut self) -> Result<bool, StoreError> {
        self.inner.maintain()
    }
    fn space(&self) -> Result<Space, StoreError> {
        self.inner.space()
    }
}

/// Fills `rows` rows with `apart` null fields apart and keys of `key_bytes`, holes them and
/// reclaims, at a fixed allowance when `full`, then removes one row. `Ok(None)` is a refusal at
/// open; otherwise what each step answered.
pub fn sequence(
    apart: usize,
    rows: usize,
    key_bytes: usize,
    full: bool,
) -> Result<Option<String>, String> {
    use exact_store_api::StoreDirectory;
    let directories = exact_store_memory::Directories::default();
    let store = Allowance {
        inner: directories.open(std::path::Path::new("wide"), 1).unwrap(),
        full: Cell::new(false),
        deleted: Cell::new(0),
    };
    let schema = wide(apart);
    let mut engine = match Engine::new(schema, store) {
        Err(DescriptorError::ApartCount(MESSAGES)) => return Ok(None),
        Err(error) => return Err(format!("open refused as {error:?}")),
        Ok(engine) => engine,
    };
    let whole = Span {
        prefix: Vec::new(),
        lo: Cut::Low,
        hi: Cut::High,
    };
    let mut seq = 0;
    let mut send = |engine: &mut Engine<'_, _>, edits: Vec<DeltaEdit>| {
        seq += 1;
        engine
            .source_grant(0)
            .apply(&batch(seq, edits.into_iter().map(delta)))
    };
    let mark = DeltaEdit::Mark(Mark {
        span: whole.clone(),
        coverage: Coverage::Loaded,
    });
    let reply = send(&mut engine, vec![mark]);
    if !matches!(reply, ApplyReply::Accepted(_)) {
        return Err(format!("mark refused: {reply:?}"));
    }
    for chunk in (0..rows).collect::<Vec<_>>().chunks(100) {
        let puts = chunk
            .iter()
            .map(|&id| DeltaEdit::Put(wide_row(id, apart, key_bytes)));
        let reply = send(&mut engine, puts.collect());
        if !matches!(reply, ApplyReply::Accepted(_)) {
            return Err(format!("fill refused: {reply:?}"));
        }
    }
    let kept = rows - 1;
    let removed = send(
        &mut engine,
        vec![DeltaEdit::Remove(vec![wide_row(kept, apart, key_bytes)
            .fields[0]
            .clone()])],
    );
    engine.mark_hole(MESSAGES, &whole).unwrap();
    engine.store().full.set(full);
    let mut calls = Vec::new();
    for _ in 0..rows.max(8) {
        let reply = engine.reclaim();
        let done = reply == Ok(false);
        calls.push(reply);
        if done {
            break;
        }
    }
    let last = calls.last().cloned();
    Ok(Some(format!(
        "remove {removed:?}; reclaim {} calls, last {last:?}, {} keys deleted at the allowance",
        calls.len(),
        engine.store().deleted.get()
    )))
}
