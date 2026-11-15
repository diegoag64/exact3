//! The interface between a host and the engine (LLP 1172.005 E4, E11, E12).
//!
//! A host posts input and runs it one turn at a time, asks the closed synchronous set,
//! delivers each completion through one door by the capability the engine minted, and
//! takes what the engine released: work, cancellations and scene revisions. Every turn
//! leaves one record. Nothing here names an executor.
#![forbid(unsafe_code)]

pub use exact_location::Refusal;
pub use exact_model::{CapabilityInfo, Source, Ticket, Verdict};
pub use exact_scene::Revision;
use serde::{Deserialize, Serialize};

/// A node as the engine's last published state names it.
pub type Node = u32;

/// Posted input. Each is one turn when run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Event {
    Press {
        node: Node,
    },
    Text {
        node: Node,
        text: String,
    },
    /// The platform's own Back from the selected visit.
    Back,
}

/// The closed synchronous set's members the slice needs (LLP 1172.005 E4). Each first
/// drains the posted input queued before it, in order, then answers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Question {
    /// The first node carrying a test id.
    Find { test_id: String },
    /// The text a node shows: its text nodes in tree order, or a field's value.
    Text { node: Node },
    /// Where a node was declared, and the design tokens its style reads.
    Site { node: Node },
    /// The app's source files, indexed by `Source::file`.
    Sources,
    /// The agent's design edit: set a token's value, then swap the plan in place.
    /// Answered with the diff's changed lines.
    SetToken { name: String, value: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Answered {
    Node(Option<Node>),
    Texts(Vec<String>),
    Site(Site),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Site {
    /// The declaration's byte range.
    pub source: Source,
    /// Style property and the token it resolved through.
    pub tokens: Vec<(String, String)>,
}

/// Work the engine released after a commit was accepted (LLP 1172.005 E12).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Work<C> {
    pub capability: C,
    /// The resource or mutation that asked.
    pub target: String,
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// The app forced it (a refresh); the carrier bypasses its cache.
    pub forced: bool,
}

/// A completion of one-shot work.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reply {
    Response {
        status: u16,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    },
    /// The carrier could not reach the server.
    Failed { message: String },
}

/// What caused a turn.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Cause {
    Open(String),
    Event(Event),
    Deliver(Ticket),
    Edit(String),
}

/// One state slot's new value, as JSON text, with the range of the assignment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Write {
    pub slot: String,
    pub value: String,
    pub source: Option<Source>,
}

/// What a read names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReadKind {
    State,
    Derive,
    Resource,
    Param,
}

/// One value a turn's evaluation read, as the source names it. A turn lists each once,
/// in the order first read; a value never read is absent, so a derive whose inputs did
/// not change and a branch not taken leave no entry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Read {
    pub kind: ReadKind,
    pub name: String,
    /// The instance that owns it: its keys from the root joined by `/`, empty at the root.
    pub scope: String,
}

/// One record per turn (LLP 1172.005 E12).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Turn {
    pub index: u64,
    pub cause: Cause,
    pub reads: Vec<Read>,
    pub writes: Vec<Write>,
    pub verdict: Verdict,
    pub released: Vec<Ticket>,
    pub cancelled: Vec<Ticket>,
    /// The URL after the turn.
    pub url: String,
}

pub trait Engine {
    /// Authority to complete one piece of work. Only the engine mints one.
    type Capability: Clone + std::fmt::Debug;

    /// What a carrier may record about a capability; it grants nothing.
    fn info(capability: &Self::Capability) -> CapabilityInfo;

    /// Queue input: `Queued`, or `QueueFull` with nothing queued.
    fn post(&mut self, event: Event) -> Verdict;

    /// Run the oldest queued input as one turn: its verdict, or `Idle` when none waits.
    fn run(&mut self) -> Verdict;

    /// A member of the closed synchronous set.
    fn sync(&mut self, question: Question) -> Result<Answered, Verdict>;

    /// The one door. `Accepted` commits the completion's turn; a capability the engine
    /// no longer holds is refused (`Cancelled`, `Consumed`, `UnknownCapability`,
    /// `WrongSession`) and nothing commits.
    fn deliver(&mut self, capability: &Self::Capability, reply: Reply) -> Verdict;

    /// Work released since the last take, in release order.
    fn take_work(&mut self) -> Vec<Work<Self::Capability>>;

    /// Issued work whose owner let it go since the last take: stop carrying it.
    fn take_cancelled(&mut self) -> Vec<Ticket>;

    /// The next scene revision, if one was published since the last take.
    fn take_revision(&mut self) -> Result<Option<Revision>, String>;

    /// Open a URL: the first open boots there; a later one navigates there, as a link does.
    /// Returns the canonical URL; a URL no route matches is refused and changes nothing.
    fn open(&mut self, url: &str) -> Result<String, Refusal>;

    /// The current URL; empty before the first open.
    fn url(&self) -> String;

    /// Turn records from index `from`.
    fn turns(&self, from: u64) -> Vec<Turn>;
}
