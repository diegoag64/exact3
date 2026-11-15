//! The records a client and a resident session exchange (LLP 1172.025 A2): one request,
//! one reply, each one line of JSON on a byte stream. Nothing here names the carrier. The
//! first is a Unix domain socket; a session on another machine is the same records over
//! another stream. Every reply carries the checkpoint the session stood at after it.
#![forbid(unsafe_code)]

use exact_engine_api::{
    Answered, CapabilityInfo, Event, Question, Refusal, Reply as Completion, Revision, Ticket,
    Turn, Verdict, Work,
};
use exact_location::Reason;
use exact_scene::{Header, Node};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::io::{self, BufRead};

/// A request on one connection. `seq` is one more than the connection's last; any other is
/// refused unread, so a carrier that reorders or repeats is caught where it happens.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub seq: u64,
    pub op: Op,
}

/// The engine's methods (LLP 1172.005), one each, then what the session adds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Op {
    Post(Event),
    Run,
    Sync(Question),
    /// Deliver a completion through the capability it answers, as the work named it.
    Answer {
        capability: CapabilityInfo,
        reply: Completion,
    },
    TakeWork,
    TakeCancelled,
    TakeRevision,
    Open(String),
    Url,
    Turns(u64),
    /// Post one input and run it, before the session takes another request: the posted
    /// verdict when it is not `Queued`, else the turn's.
    Input(Event),
    /// Released work not yet answered or cancelled.
    Outstanding,
    /// Refused when `within_ms` is over [`LONGEST_WAIT_MS`].
    Wait {
        until: Until,
        within_ms: u64,
    },
    /// Replace the engine with a fresh one replayed to this checkpoint.
    Reopen(String),
    Close,
}

/// The longest bound a wait takes: a day.
pub const LONGEST_WAIT_MS: u64 = 86_400_000;

/// What a wait waits for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Until {
    /// A text node or field under the first node with this test id shows exactly `text`.
    Shows { test_id: String, text: String },
    /// The work is answered or cancelled.
    Settled(Ticket),
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Reply {
    pub seq: u64,
    /// `<turns>.<digest>`: the journal's first `turns` entries, and their digest.
    pub checkpoint: String,
    pub result: Result<Answer, Refused>,
}

/// One answer per op; a sync's refusal and a posted verdict are both `Verdict`.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    Verdict(Verdict),
    Answered(Answered),
    Work(Vec<Work<CapabilityInfo>>),
    Tickets(Vec<Ticket>),
    Revision(Result<Option<Published>, String>),
    Opened(Result<String, Unrouted>),
    Url(String),
    Turns(Vec<Turn>),
    /// What satisfied a wait: the texts shown, or how the work settled.
    Held(String),
    Closed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refused {
    pub code: Code,
    pub message: String,
}

impl Refused {
    pub fn new(code: Code, message: impl Into<String>) -> Self {
        let message = message.into();
        Self { code, message }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Code {
    /// The session has closed; nothing ran.
    Closed,
    OutOfOrder,
    /// The line is not a request, or a value in it is out of range.
    Malformed,
    UnknownCheckpoint,
    /// A replay differed from the journal; the engine was not replaced.
    NotReproduced,
    /// A wait's bound passed; the message names the last value seen.
    Missed,
}

/// The id of a checkpoint: `turns` journal entries whose digest is `digest`.
pub fn checkpoint(turns: u64, digest: u64) -> String {
    format!("{turns}.{digest:016x}")
}

pub fn parse_checkpoint(id: &str) -> Option<(u64, u64)> {
    let (turns, digest) = id.split_once('.')?;
    Some((turns.parse().ok()?, u64::from_str_radix(digest, 16).ok()?))
}

/// Write one record as one line.
pub fn send<T: Serialize>(to: &mut impl io::Write, record: &T) -> io::Result<()> {
    let mut line = serde_json::to_vec(record)?;
    line.push(b'\n');
    to.write_all(&line)?;
    to.flush()
}

/// Read one record; `Ok(None)` at the end of the stream.
pub fn receive<T: DeserializeOwned>(from: &mut impl BufRead) -> io::Result<Option<T>> {
    let mut line = String::new();
    if from.read_line(&mut line)? == 0 {
        return Ok(None);
    }
    Ok(Some(serde_json::from_str(&line)?))
}

/// A published scene revision, as its records.
#[derive(Debug, Serialize, Deserialize)]
pub struct Published {
    pub header: Header,
    pub nodes: Vec<Node>,
    pub utf8: Vec<u8>,
}

impl From<Revision> for Published {
    fn from(
        Revision {
            header,
            nodes,
            utf8,
        }: Revision,
    ) -> Self {
        Self {
            header,
            nodes,
            utf8,
        }
    }
}

impl From<Published> for Revision {
    fn from(
        Published {
            header,
            nodes,
            utf8,
        }: Published,
    ) -> Self {
        Self {
            header,
            nodes,
            utf8,
        }
    }
}

/// A URL no route matched: the router's refusal, its fix as owned text, since the engine
/// keeps it as static text.
#[derive(Debug, Serialize, Deserialize)]
pub struct Unrouted {
    pub reason: Reason,
    pub detail: String,
    pub fix: String,
}

impl From<Refusal> for Unrouted {
    fn from(
        Refusal {
            reason,
            detail,
            fix,
        }: Refusal,
    ) -> Self {
        let fix = fix.to_string();
        Self {
            reason,
            detail,
            fix,
        }
    }
}

impl Unrouted {
    /// The refusal again. A client keeps its fix for as long as it runs, one per refused
    /// open it reads.
    pub fn refusal(self) -> Refusal {
        let (reason, detail, fix) = (self.reason, self.detail, self.fix.leak());
        Refusal {
            reason,
            detail,
            fix,
        }
    }
}
