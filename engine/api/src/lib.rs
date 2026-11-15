//! The host and engine boundary (LLP 1172.005 E4, E11, E12).
#![forbid(unsafe_code)]
pub use exact_location::Refusal;
pub use exact_model::{CapabilityInfo, Source, Ticket, Verdict};
pub use exact_scene::{Acknowledgement, Metrics, Revision};
use serde::{Deserialize, Serialize};
/// Viewport and body font size, in points.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Viewport {
    pub width: f32,
    pub height: f32,
    pub font: f32,
}
/// Synchronous platform answers during layout, only within a host call.
pub trait Platform {
    /// Measure body text at `size` points; `width` is the widest a line may be.
    /// Infinite means unwrapped; `0.0` wraps at every opportunity (the narrowest wrapping).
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
    /// A `Press` or `Text` aimed at a shown node (LLP 1172.023.000 R9).
    /// Dispatch requires the shown identity and a current target that still takes input;
    /// otherwise `Dropped`, with no handler or write.
    Shown {
        revision: u64,
        generation: u32,
        input: Box<Event>,
    },
}
/// Each synchronous question drains earlier posted input in order (LLP 1172.005 E4).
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
    /// Set a token, swap the plan in place, and return the diff's changed lines.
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
/// Transport failure class; status and decode failures expose `error`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FailureKind {
    Network,
    Timeout,
    Refused,
    Status,
    Decode,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reply {
    Response {
        status: u16,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    },
    Failed {
        kind: FailureKind,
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
    /// Run the oldest queued input as one turn, or return `Idle` when none waits.
    fn run(&mut self) -> Verdict;
    fn sync(&mut self, question: Question) -> Result<Answered, Verdict>;
    /// The completion door: `Accepted` commits; `Cancelled`, `Consumed`,
    /// `UnknownCapability` or `WrongSession` commits nothing.
    fn deliver(&mut self, capability: &Self::Capability, reply: Reply) -> Verdict;
    /// Drain released work in order.
    fn take_work(&mut self) -> Vec<Work<Self::Capability>>;
    /// Drain cancellations: stop carrying these tickets.
    fn take_cancelled(&mut self) -> Vec<Ticket>;
    /// Drain earlier input, then lay out at `viewport` for the next revision (LLP 1172.005 E4).
    /// Nonpositive or nonfinite components: `AppRefused`, without layout or publication.
    fn resize(&mut self, viewport: Viewport) -> Verdict;
    /// Acknowledge presentation (LLP 1172.023.000 R13): the next change uses this base.
    /// While unacknowledged, takes return nothing and changes coalesce.
    /// Refuse untaken revisions, other sessions or generations with `OutOfOrder`,
    /// `WrongSession` or `StaleGeneration`, respectively.
    fn acknowledge(&mut self, shown: Acknowledgement) -> Verdict;
    fn take_revision(&mut self) -> Result<Option<Revision>, String>;
    /// Boot or navigate to a URL, returning its canonical form; unmatched URLs change nothing.
    fn open(&mut self, url: &str) -> Result<String, Refusal>;
    fn url(&self) -> String;
    fn turns(&self, from: u64) -> Vec<Turn>;
}
