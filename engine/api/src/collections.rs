//! The collection's receiver (LLP 1172.026.006 §4), compiled as its own crate: an origin
//! collection's open, edits and reads, and a served collection's replace.
//!
//! A host whose plan has an origin collection names [`Collections`]; one whose plan has
//! none names nothing here and links none of it. Each item of work carries a capability
//! the runner minted for that one open, edit or read. The carrier performs it against the
//! origin port and answers once through [`Collections::deliver_collection`], which checks
//! the capability's session, construction, ticket, kind and consumption before it reads
//! the answer, as [`exact_engine_api::Engine::deliver`] does for one-shot work.
#![forbid(unsafe_code)]

pub use exact_collection_api::origin::{
    collection_id, Edit, EditDelivery, EditReply, OperationId, OriginHead, OriginPort,
    OriginRefusal, OriginWindow, Write,
};
use exact_engine_api::{CapabilityInfo, Engine, Verdict};

/// The operation a collection capability was minted for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CollectionKind {
    Open,
    Edit,
    Read,
    Replace,
}

/// One operation on the origin port.
#[derive(Clone, Debug, PartialEq)]
pub enum CollectionOp {
    /// Compare the full names and read the recovered head.
    Open { app_id: String, name: String },
    /// Install one turn's points at the settled head.
    Edit(Edit),
    /// Read up to `limit` rows forward from `from`.
    Read {
        from: exact_collection_api::Cut,
        limit: usize,
    },
    /// Replace every row of a served collection with `rows`, in one strict commit of its
    /// source: the whole span, so a row the reply does not hold is removed.
    Replace {
        rows: Vec<exact_collection_api::Row>,
    },
}

impl CollectionOp {
    /// The kind of answer this operation takes.
    pub fn kind(&self) -> CollectionKind {
        match self {
            Self::Open { .. } => CollectionKind::Open,
            Self::Edit(_) => CollectionKind::Edit,
            Self::Read { .. } => CollectionKind::Read,
            Self::Replace { .. } => CollectionKind::Replace,
        }
    }
}

/// Why a served collection's replace was refused. Nothing was committed.
#[derive(Clone, Debug, PartialEq)]
pub enum ReplaceRefusal {
    /// The partition holds an origin collection, which a source does not write.
    NotServed,
    /// The collection has not opened: a replace before a successful open commits nothing.
    NotOpened,
    /// The port refused before the store was asked: not open, or the store's reason.
    Port(OriginRefusal),
    /// The store refused the source's batch, all of it.
    Store(exact_collection_api::Refusal),
}

impl std::fmt::Display for ReplaceRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotServed => f.write_str("write an origin collection's rows through its edits"),
            Self::NotOpened => f.write_str("open the collection before replacing its rows"),
            Self::Port(why) => why.fmt(f),
            // One reply is one commit: a reply too large for one is refused whole.
            Self::Store(exact_collection_api::Refusal::OversizeBatch(size)) => write!(
                f,
                "a reply too large for one commit: its rows take {} bytes of the {} one commit holds; serve fewer or smaller rows",
                size.actual, size.limit
            ),
            Self::Store(why) => f.write_str(why.remedy()),
        }
    }
}

/// The answer to one [`CollectionWork`] item, by the operation it answers.
#[derive(Clone, Debug, PartialEq)]
pub enum CollectionReply {
    Opened(Result<OriginHead, OriginRefusal>),
    Edited(EditDelivery),
    Read(Result<OriginWindow, OriginRefusal>),
    /// The source's head after the replace commit; it names no operation.
    Replaced(Result<OriginHead, ReplaceRefusal>),
}

impl CollectionReply {
    /// The kind of capability this answer settles.
    pub fn kind(&self) -> CollectionKind {
        match self {
            Self::Opened(_) => CollectionKind::Open,
            Self::Edited(_) => CollectionKind::Edit,
            Self::Read(_) => CollectionKind::Read,
            Self::Replaced(_) => CollectionKind::Replace,
        }
    }
}

/// Collection work released by an accepted turn, in issue order.
#[derive(Clone, Debug, PartialEq)]
pub struct CollectionWork<C> {
    pub capability: C,
    pub op: CollectionOp,
}

/// An engine whose plan has an origin collection.
pub trait Collections: Engine {
    /// A capability for one collection operation; it names its kind.
    type CollectionCapability: Clone + std::fmt::Debug;
    /// The capability's session, construction, owner and ticket.
    fn collection_info(capability: &Self::CollectionCapability) -> CapabilityInfo;
    /// Drain released collection work, in issue order.
    fn take_collection_work(&mut self) -> Vec<CollectionWork<Self::CollectionCapability>>;
    /// The collection's door. `Accepted` commits the answer's turn; `WrongSession`,
    /// `StaleGeneration`, `UnknownCapability`, `Consumed` and `ReplyRefused` (an answer of
    /// another kind, a malformed one, or one that does not fit the outstanding work)
    /// commit nothing and leave the capability as it was. `Cancelled` answers a read a
    /// newer demand superseded: it commits and fails nothing, and retires the capability.
    fn deliver_collection(
        &mut self,
        capability: &Self::CollectionCapability,
        reply: CollectionReply,
    ) -> Verdict;
}
