//! The host and engine boundary (LLP 1172.005 E4, E11, E12).
#![forbid(unsafe_code)]
pub use exact_location::Refusal;
pub use exact_model::{CapabilityInfo, Source, Ticket, Verdict};
pub use exact_scene::{Acknowledgement, Metrics, Revision};
use serde::{Deserialize, Serialize};
/// What the display gives layout: the viewport in points and the body font size in points.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Viewport {
    pub width: f32,
    pub height: f32,
    pub font: f32,
}
/// What only the platform can answer, asked synchronously during layout. An engine is
/// constructed with one; it is never asked outside a call the host made.
pub trait Platform {
    /// The size of `text` in the platform's body font at `size` points, wrapped within
    /// `width` points (infinite when unconstrained).
    fn measure(&self, text: &str, size: f32, width: f32) -> Metrics;
}
pub type Node = u32;
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Event {
    Press {
        node: Node,
    },
    Text {
        node: Node,
        text: String,
    },
    Back,
    /// Input a presenter aimed at a node as revision `revision` showed it, at node generation
    /// `generation`. Run, it is `input` if the node still has that generation and takes input
    /// (LLP 1172.023.000 R9); otherwise the turn's verdict is `Dropped`, no handler runs and
    /// nothing is written. `input` is a `Press` or a `Text`.
    Shown {
        revision: u64,
        generation: u32,
        input: Box<Event>,
    },
}
/// The closed synchronous set's members the slice needs (LLP 1172.005 E4). Each first
/// drains the posted input queued before it, in order, then answers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Question {
    Find {
        test_id: String,
    },
    Text {
        node: Node,
    },
    Site {
        node: Node,
    },
    Sources,
    /// The agent's design edit: set a token's value, then swap the plan in place.
    /// Answered with the diff's changed lines.
    SetToken {
        name: String,
        value: String,
    },
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Answered {
    Node(Option<Node>),
    Texts(Vec<String>),
    Site(Site),
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Site {
    pub source: Source,
    pub tokens: Vec<(String, String)>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Work<C> {
    pub capability: C,
    pub target: String,
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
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
    Failed {
        message: String,
    },
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Cause {
    Open(String),
    Event(Event),
    Deliver(Ticket),
    Edit(String),
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Write {
    pub slot: String,
    pub value: String,
    pub source: Option<Source>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReadKind {
    State,
    Derive,
    Resource,
    Param,
}
/// Values read during a turn, in first-read order, each listed once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Read {
    pub kind: ReadKind,
    pub name: String,
    /// The instance that owns it: its keys from the root joined by `/`, empty at the root.
    pub scope: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Turn {
    pub index: u64,
    pub cause: Cause,
    pub reads: Vec<Read>,
    pub writes: Vec<Write>,
    pub verdict: Verdict,
    pub released: Vec<Ticket>,
    pub cancelled: Vec<Ticket>,
    pub url: String,
}
pub trait Engine {
    type Capability: Clone + std::fmt::Debug;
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
    /// The display changed. In the closed synchronous set (LLP 1172.005 E4): it first runs
    /// the posted input queued before it, in order, then lays out at `viewport`; the next
    /// revision taken is that layout. A viewport that is not positive and finite is refused
    /// (`AppRefused`), lays nothing out and publishes nothing.
    fn resize(&mut self, viewport: Viewport) -> Verdict;
    /// The presenter presented this revision (LLP 1172.023.000 R13). The next change is made
    /// against the last revision acknowledged. While a taken revision is unacknowledged,
    /// `take_revision` returns nothing; what changed meanwhile arrives as one change after the
    /// acknowledgement. An acknowledgement of a revision that was not taken, or of another
    /// session or generation, is refused (`OutOfOrder`, `WrongSession`, `StaleGeneration`).
    fn acknowledge(&mut self, shown: Acknowledgement) -> Verdict;
    /// The next scene revision, if one was published since the last take. A taken revision
    /// is in flight until acknowledged.
    fn take_revision(&mut self) -> Result<Option<Revision>, String>;
    /// Open a URL: the first open boots there; a later one navigates there, as a link does.
    /// Returns the canonical URL; a URL no route matches is refused and changes nothing.
    fn open(&mut self, url: &str) -> Result<String, Refusal>;
    fn url(&self) -> String;
    fn turns(&self, from: u64) -> Vec<Turn>;
}
