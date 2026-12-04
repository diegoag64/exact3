//! Source-free collection ports for LLP 1172.026.006.

use crate::*;
use exact_store_api::{Epoch, MAX_BATCH_BYTES};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fmt};

/// An operation's partition-unique identity, retained across reopen (§4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OperationId {
    pub epoch: Epoch,
    pub counter: u64,
}

/// The full origin head. Creation records sequence zero and no operation (§3).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OriginHead {
    pub seq: u64,
    pub last_op: Option<OperationId>,
}

/// One turn's writes, stamped with the full settled head before posting (§4).
#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    pub collection: CollectionId,
    pub op: OperationId,
    pub expected_head: OriginHead,
    pub writes: Vec<Write>,
}

/// A point in the edit's statement order, checked against the earlier points (§3–4).
#[derive(Clone, Debug, PartialEq)]
pub enum Write {
    Add(Row),
    Put(Row),
    /// The named fields of the row with this key change and the others stay (LLP 1203.001
    /// §3): (field number in the shape, value), ascending, distinct, never the key's field
    /// and never empty. An absent key is refused, `KeyMissing`.
    Set {
        key: Key,
        fields: Vec<(u32, Value)>,
    },
    Remove(Key),
}

/// The definite result. A refusal leaves the edit unapplied (§4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditReply {
    Committed { op: OperationId, head: OriginHead },
    Refused { op: OperationId, why: OriginRefusal },
}

/// An uncertain delivery fences the old handle and requires reopening (§6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditDelivery {
    Answer(EditReply),
    Reconcile { op: OperationId },
}

/// A reason and remedy for a refused origin operation (§3–6). `OtherApp` is the app id and
/// collection name the store's catalog holds where the app id is not the opener's: the rows
/// are that app's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OriginRefusal {
    SourceAssigned,
    IdCollision,
    InvalidCatalog,
    Descriptor,
    ProductLinks { name: Box<str> },
    OtherApp { app: Box<str>, name: Box<str> },
    NotOpen,
    Damaged,
    RecoveryRequired,
    EditSize(usize),
    KeyPresent { index: usize },
    KeyMissing { index: usize },
    InvalidWrite { index: usize, reason: Invalid },
    InvalidWindow(Invalid),
    Store(StoreWhy),
}

impl fmt::Display for OriginRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SourceAssigned => f.write_str("remove the source binding from the origin"),
            Self::IdCollision => f.write_str("choose a collection name with a distinct ID"),
            Self::InvalidCatalog => {
                f.write_str("supply a valid origin catalog containing the collection")
            }
            Self::Descriptor => f.write_str("open with the installed origin declaration"),
            Self::ProductLinks { name } => write!(
                f,
                "collection {name:?}: regenerate its product links from the admitted plan"
            ),
            Self::OtherApp { app, name } => {
                write!(
                    f,
                    "open as the app `{app}`, whose collection `{name}` these rows are"
                )
            }
            Self::NotOpen => f.write_str("open the origin before editing or reading"),
            Self::Damaged => f.write_str("preserve the rows and reopen from an intact head"),
            Self::RecoveryRequired => f.write_str("reopen and reconcile the pending operation"),
            Self::EditSize(n) => write!(f, "edit has {n} writes. Submit one to eight writes"),
            Self::KeyPresent { index } => write!(f, "key exists at write {index}. Use put"),
            Self::KeyMissing { index } => {
                write!(f, "no row has this key at write {index}. Use add or put")
            }
            Self::InvalidWrite { index, reason } => write!(f, "correct write {index} ({reason:?})"),
            Self::InvalidWindow(reason) => write!(f, "correct the window cut ({reason:?})"),
            Self::Store(why) => fmt::Display::fmt(why, f),
        }
    }
}

impl std::error::Error for OriginRefusal {}

/// The next action after a byte-store refusal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoreWhy {
    CorrectKeySize,
    UseApplicationKey,
    ReduceBatch,
    OpenAsCurrentWriter,
    RetryWhenAvailable,
    FreeSpaceAndRetry,
    ReopenStore,
    UseByteStoreDirectory,
    UseCompatibleBuild,
    RestoreIntactStore,
}

impl fmt::Display for StoreWhy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::CorrectKeySize => "correct the key size and submit again",
            Self::UseApplicationKey => "choose a key outside the store's reserved prefix",
            Self::ReduceBatch => "shorten the rows or submit fewer writes",
            Self::OpenAsCurrentWriter => "open as the current writer",
            Self::RetryWhenAvailable => "retry after the store is available",
            Self::FreeSpaceAndRetry => "free store space and submit again",
            Self::ReopenStore => "resolve the I/O failure and reopen the store",
            Self::UseByteStoreDirectory => "use a byte-store directory",
            Self::UseCompatibleBuild => "open with a compatible build",
            Self::RestoreIntactStore => "preserve the data and restore from an intact store",
        })
    }
}

/// Rows at the head used to read them, in ascending collection order (§5).
#[derive(Clone, Debug, PartialEq)]
pub struct OriginWindow {
    pub head: OriginHead,
    pub rows: Run,
}

/// The one writer and its window reader (§3–6).
pub trait OriginPort {
    /// Compare the full app and collection names and read the recovered head (§3, §6).
    fn open(&mut self, app_id: &str, name: &str) -> Result<OriginHead, OriginRefusal>;

    /// Read the full head on demand. A fenced handle must reopen (§3, §6).
    fn head(&self) -> Result<OriginHead, OriginRefusal>;

    /// Check the full expected head and install one to eight points and the next head together (§4).
    /// The head knows only the last operation, so §6 guarantees that points are never posted twice.
    /// The store decides whether the encoded batch fits, and the interim's row bound can differ near that limit.
    fn edit(&mut self, edit: Edit) -> EditDelivery;

    /// Read up to `limit` rows beyond the cut in the selected direction, at one head (§5).
    fn read(&self, from: &Cut, reverse: bool, limit: usize) -> Result<OriginWindow, OriginRefusal>;
}

/// Which complete state is left by an uncertain result in the interim (§6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Uncertain {
    Applied,
    Unapplied,
}

/// Compute the collection ID from the length-prefixed UTF-8 names (§3).
pub fn collection_id(app_id: &str, name: &str) -> Result<CollectionId, Invalid> {
    let mut hash = Sha256::new();
    for part in [app_id, name] {
        let length = u32::try_from(part.len()).map_err(|_| Invalid::Length)?;
        hash.update(length.to_be_bytes());
        hash.update(part.as_bytes());
    }
    Ok(u32::from_be_bytes(hash.finalize()[..4].try_into().unwrap()))
}

/// Check the origin declaration and its selected order before opening either store.
pub fn check_catalog<'a>(
    catalog: &'a Descriptor<'a>,
    app_id: &str,
    name: &str,
    projected: bool,
) -> Result<&'a Collection<'a>, OriginRefusal> {
    use OriginRefusal::*;
    let id = collection_id(app_id, name).map_err(|_| InvalidCatalog)?;
    let collection = catalog.collection(id).map_err(|_| InvalidCatalog)?;
    let unselected = || ProductLinks { name: name.into() };
    if catalog.sources.iter().any(|s| s.collections.contains(&id)) {
        return Err(if projected {
            unselected()
        } else {
            SourceAssigned
        });
    }
    // The catalog's declarations must be sound. An origin owns its own writes.
    match catalog.validate() {
        Ok(()) | Err(DescriptorError::MissingOwner(_)) => {}
        Err(DescriptorError::DuplicateCollection(_)) => return Err(IdCollision),
        Err(_) => return Err(InvalidCatalog),
    }
    collection
        .check_origin_order()
        .map_err(|_| InvalidCatalog)?;
    if collection.key_ascending() == projected {
        return Err(unselected());
    }
    Ok(collection)
}

/// Independent sorted-map implementation of the origin port (§9).
pub struct OriginInterim<'a> {
    names: (&'a str, &'a str),
    collection: &'a Collection<'a>,
    edit: Option<EditLink>,
    rows: BTreeMap<Vec<u8>, Presented>,
    positions: Option<Box<ordered::Map<Vec<u8>, Vec<u8>>>>,
    stored: Option<OriginHead>,
    blocked: Option<OriginRefusal>,
    uncertain: Option<Uncertain>,
}

type AdvanceResult = Result<Option<OriginHead>, OriginRefusal>;
type StagedRow = (Vec<u8>, Presented);

/// A product's selected edit for an interim origin with a projected order.
#[derive(Clone, Copy)]
pub struct EditLink(fn(&mut OriginInterim<'_>, Edit) -> AdvanceResult);

impl EditLink {
    /// Edit both the primary lookup and the position index in one commit.
    pub const PROJECTED: Self = Self(advance_projected);
}

#[inline(never)]
fn advance_projected(port: &mut OriginInterim<'_>, edit: Edit) -> AdvanceResult {
    port.advance_ordered::<true>(edit, |_| {})
}

impl<'a> OriginInterim<'a> {
    /// Admit an origin with ascending primary-key order.
    pub fn admit(
        catalog: &'a Descriptor<'a>,
        app_id: &'a str,
        name: &'a str,
    ) -> Result<Self, OriginRefusal> {
        Self::admit_selected(catalog, app_id, name, None)
    }

    /// Admit the origin with the interim entry selected by the product's links.
    pub fn admit_selected(
        catalog: &'a Descriptor<'a>,
        app_id: &'a str,
        name: &'a str,
        edit: Option<EditLink>,
    ) -> Result<Self, OriginRefusal> {
        let collection = check_catalog(catalog, app_id, name, edit.is_some())?;
        Ok(Self {
            names: (app_id, name),
            collection,
            edit,
            rows: BTreeMap::new(),
            positions: None,
            stored: Some(OriginHead::default()),
            blocked: Some(OriginRefusal::NotOpen),
            uncertain: None,
        })
    }

    /// Arrange an uncertain result for the next otherwise-committable edit (§6).
    pub fn uncertain_next(&mut self, outcome: Uncertain) {
        self.uncertain = Some(outcome);
    }

    fn recovered(&self) -> Result<OriginHead, OriginRefusal> {
        let valid = |head: &OriginHead| (head.seq == 0) == head.last_op.is_none();
        self.stored.filter(valid).ok_or(OriginRefusal::Damaged)
    }

    fn point<const PROJECTED: bool>(
        &self,
        write: Write,
    ) -> Result<(Vec<u8>, Option<StagedRow>), Invalid> {
        let row = match write {
            Write::Add(row) | Write::Put(row) => row,
            Write::Set { key, .. } | Write::Remove(key) => {
                let bytes = if PROJECTED {
                    self.collection.key(&key)?
                } else {
                    let order = key.clone();
                    self.collection.position_key(&Position { order, key })?
                };
                return Ok((bytes, None));
            }
        };
        let position = self.collection.position(&row)?;
        let encoded = self.collection.position_key(&position)?;
        let (key_bytes, indexed) = if PROJECTED {
            (self.collection.key(&position.key)?, encoded)
        } else {
            (encoded, Vec::new())
        };
        let mut bytes = Vec::new();
        row.write(&mut bytes)?;
        require(bytes.len() <= MAX_BATCH_BYTES, Invalid::Length)?;
        let collection = self.collection.id;
        let key = position.key.clone();
        let at = Located {
            identity: Identity { collection, key },
            position,
        };
        Ok((key_bytes, Some((indexed, Presented { at, row }))))
    }

    fn retained<const PROJECTED: bool>(&self, key: &[u8]) -> Option<&Presented> {
        let at = if PROJECTED {
            self.positions.as_ref()?.get(key)?.as_slice()
        } else {
            key
        };
        self.rows.get(at)
    }

    // One head read and at most four units per point before committing. Commit
    // writes each distinct key and the successor head. A projected order adds
    // one key lookup per point and updates both indexes per changed key. Size and fence refusals
    // stop before the map is touched.
    fn advance(&mut self, edit: Edit) -> AdvanceResult {
        if let Some(EditLink(advance)) = self.edit {
            return advance(self, edit);
        }
        self.advance_ordered::<false>(edit, |_| {})
    }

    #[inline(never)]
    fn advance_ordered<const PROJECTED: bool>(
        &mut self,
        edit: Edit,
        mut visit: impl FnMut(usize),
    ) -> AdvanceResult {
        use OriginRefusal::*;
        visit(1); // current head
        let head = self.head()?;
        let addressed = edit.collection == self.collection.id;
        addressed.then_some(()).ok_or(NotOpen)?;
        let (Some(seq), true) = (
            head.seq.checked_add(1),
            head == edit.expected_head && head.last_op != Some(edit.op),
        ) else {
            self.blocked = Some(Damaged);
            return Err(Damaged);
        };
        let count = edit.writes.len();
        if !(1..=8).contains(&count) {
            return Err(EditSize(count));
        }

        let mut staged: Vec<(Vec<u8>, Option<StagedRow>)> = Vec::with_capacity(count);
        for (index, write) in edit.writes.into_iter().enumerate() {
            visit(4); // validation, staged and retained lookups, staging
            let invalid = |reason| InvalidWrite { index, reason };
            let add = matches!(&write, Write::Add(_));
            let (key, row) = match write {
                Write::Set { key, fields } => {
                    self.collection.check_set(&fields).map_err(invalid)?;
                    let (key, _) = self
                        .point::<PROJECTED>(Write::Remove(key))
                        .map_err(invalid)?;
                    let prior = staged
                        .iter()
                        .find(|(staged, _)| staged == &key)
                        .map(|(_, row)| row);
                    let prior = prior.map_or_else(
                        || self.retained::<PROJECTED>(&key),
                        |row| row.as_ref().map(|(_, row)| row),
                    );
                    let mut row = prior.ok_or(KeyMissing { index })?.row.clone();
                    self.collection.merge(&mut row, fields).map_err(invalid)?;
                    self.point::<PROJECTED>(Write::Put(row)).map_err(invalid)?
                }
                write => self.point::<PROJECTED>(write).map_err(invalid)?,
            };
            let entry = staged.iter_mut().find(|(staged, _)| staged == &key);
            if add {
                let prior = entry.as_ref().map(|(_, row)| row.is_some());
                if prior.unwrap_or_else(|| self.retained::<PROJECTED>(&key).is_some()) {
                    return Err(KeyPresent { index });
                }
            }
            if let Some((_, prior)) = entry {
                *prior = row;
            } else {
                staged.push((key, row));
            }
        }

        let uncertain = self.uncertain.take();
        let last_op = Some(edit.op);
        let head = OriginHead { seq, last_op };
        if uncertain != Some(Uncertain::Unapplied) {
            visit(1 + staged.len()); // successor head and retained mutations
            for (key, row) in staged {
                if PROJECTED {
                    let positions = self.positions.get_or_insert_with(Default::default);
                    if let Some(old) = positions.remove(&key) {
                        self.rows.remove(&old);
                    }
                    if let Some((at, row)) = row {
                        positions.insert(key, at.clone());
                        self.rows.insert(at, row);
                    }
                } else if let Some((_, row)) = row {
                    self.rows.insert(key, row);
                } else {
                    self.rows.remove(&key);
                }
            }
            self.stored = Some(head);
        }
        self.blocked = uncertain.map(|_| RecoveryRequired);
        Ok(uncertain.is_none().then_some(head))
    }

    // One head read, one range seek, and at most limit row materializations.
    fn read_with(
        &self,
        from: &Cut,
        reverse: bool,
        limit: usize,
        mut materialize: impl FnMut(&Presented) -> Presented,
    ) -> Result<OriginWindow, OriginRefusal> {
        let head = self.head()?;
        let collection = self.collection;
        let cut = collection
            .cut_key(&[], from)
            .map_err(OriginRefusal::InvalidWindow)?;
        let (mut range, next) = if reverse {
            (
                self.rows.range(..cut),
                DoubleEndedIterator::next_back as fn(&mut _) -> _,
            )
        } else {
            (self.rows.range(cut..), Iterator::next as fn(&mut _) -> _)
        };
        let scan = std::iter::from_fn(|| next(&mut range));
        let mut rows: Run = scan.take(limit).map(|(_, row)| materialize(row)).collect();
        if reverse {
            rows.reverse();
        }
        Ok(OriginWindow { head, rows })
    }
}

impl OriginPort for OriginInterim<'_> {
    fn open(&mut self, app_id: &str, name: &str) -> Result<OriginHead, OriginRefusal> {
        let names_match = self.names == (app_id, name);
        names_match.then_some(()).ok_or(OriginRefusal::Descriptor)?;
        let head = self.recovered()?;
        self.blocked = None;
        Ok(head)
    }

    fn head(&self) -> Result<OriginHead, OriginRefusal> {
        self.blocked.clone().map_or_else(|| self.recovered(), Err)
    }

    fn edit(&mut self, edit: Edit) -> EditDelivery {
        let op = edit.op;
        match self.advance(edit) {
            Ok(Some(head)) => EditDelivery::Answer(EditReply::Committed { op, head }),
            Ok(None) => EditDelivery::Reconcile { op },
            Err(why) => EditDelivery::Answer(EditReply::Refused { op, why }),
        }
    }

    fn read(&self, from: &Cut, reverse: bool, limit: usize) -> Result<OriginWindow, OriginRefusal> {
        self.read_with(from, reverse, limit, Presented::clone)
    }
}

mod tests;
