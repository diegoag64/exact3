//! The host and engine boundary (LLP 1172.005 E4, E11, E12).
#![forbid(unsafe_code)]
pub use exact_location::Refusal;
pub use exact_model::{CapabilityInfo, Source, Ticket, Verdict};
pub use exact_scene::{Acknowledgement, Metrics, Observation, Revision};
use serde::{Deserialize, Serialize};
/// Viewport and body font size, in points.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Viewport {
    pub width: f32,
    pub height: f32,
    pub font: f32,
}
/// What only the platform can answer, asked synchronously during layout and only within a
/// call the host made.
pub trait Platform {
    /// The size of `text` in the platform's body font at `size` points. `width` is the widest a
    /// line may be: infinite means unwrapped, and `0.0` wraps at every opportunity.
    fn measure(&self, text: &str, size: f32, width: f32) -> Metrics;
}
pub type Node = u32;
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Event {
    Press {
        node: Node,
    },
    Text {
        node: Node,
        text: String,
    },
    Back,
    /// What the platform did (LLP 1172.023.000 §5), posted like any input. The record's value
    /// range indexes `value`. One whose node or generation its revision no longer holds is
    /// recorded and writes nothing.
    Observed {
        record: Observation,
        value: Vec<u8>,
    },
    /// A `Press` or `Text` aimed at a node as `revision` showed it (R14). It runs only if that
    /// identity was shown and the node still exists at that generation, is uncovered and takes
    /// input when dispatched; otherwise `Dropped`, with no handler and no write.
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
    /// Set a design token, swap the plan in place, and return the changed lines.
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
/// How a request failed before a usable reply. `Status` and `Decode` give the app `error`;
/// the others give `offline`, `timeout` and `refused`.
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
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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
    /// A mutation status loaded by the turn.
    Mutation,
    Param,
}
/// A value read during a turn. A turn lists its reads in first-read order, each once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Read {
    pub kind: ReadKind,
    pub name: String,
    /// Owning instance keys joined by `/`, empty at the root.
    pub scope: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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
    /// Run the oldest queued input as one turn; `Idle` when none waits.
    fn run(&mut self) -> Verdict;
    fn sync(&mut self, question: Question) -> Result<Answered, Verdict>;
    /// The completion door: `Accepted` commits; `Cancelled`, `Consumed`, `UnknownCapability`
    /// and `WrongSession` commit nothing.
    fn deliver(&mut self, capability: &Self::Capability, reply: Reply) -> Verdict;
    /// Drain released work, in order.
    fn take_work(&mut self) -> Vec<Work<Self::Capability>>;
    /// Drain cancellations: stop carrying these tickets.
    fn take_cancelled(&mut self) -> Vec<Ticket>;
    /// Drain earlier input, then lay out at `viewport` for the next revision. A nonpositive or
    /// nonfinite component is `AppRefused`, with no layout and nothing published.
    fn resize(&mut self, viewport: Viewport) -> Verdict;
    /// The host presented this revision (R13): the next change is against it. Until then
    /// `take_revision` returns nothing and changes coalesce. A revision that was not taken, or
    /// another session or generation: `OutOfOrder`, `WrongSession`, `StaleGeneration`.
    fn acknowledge(&mut self, shown: Acknowledgement) -> Verdict;
    /// The host could not apply the revision in flight: the next take is a whole snapshot,
    /// even if nothing changed. Refusals as for `acknowledge`; a revision already settled is
    /// `OutOfOrder`.
    fn refuse(&mut self, shown: Acknowledgement) -> Verdict;
    /// The next revision to present, if one is published and none is in flight.
    fn take_revision(&mut self) -> Result<Option<Revision>, String>;
    /// Boot or navigate to a URL, returning its canonical form; an unmatched URL selects the
    /// not-found route when the app declares one.
    fn open(&mut self, url: &str) -> Result<String, Refusal>;
    fn url(&self) -> String;
    fn turns(&self, from: u64) -> Vec<Turn>;
}
