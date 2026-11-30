//! The framed request and reply between a resident simulator and its session's carrier.
use exact_engine_api::{Call, CapabilityInfo, Cause, Read, Reply, Ticket, Verdict, Write};
use exact_scene::Target;
use serde::{Deserialize, Serialize};

/// A separate listener round trip takes released work or delivers one typed reply.
#[derive(Clone, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AppCalls {
    pub seq: u64,
    pub app_calls: AppCallRequest,
}

#[derive(Clone, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AppCallRequest {
    Take,
    Deliver {
        capability: CapabilityInfo,
        reply: Reply,
    },
    Inspect,
}

/// Metadata crosses the socket. The resident keeps the capabilities that can deliver.
#[derive(Deserialize, Serialize)]
pub struct AppCallExchange<T = AppCallTurn> {
    pub released: Vec<Call<CapabilityInfo>>,
    pub cancelled: Vec<Ticket>,
    pub verdict: Option<Verdict>,
    pub work: AppCallWork,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inspection: Option<AppCallInspection<T>>,
}

impl<T> Default for AppCallExchange<T> {
    fn default() -> Self {
        Self {
            released: Vec::new(),
            cancelled: Vec::new(),
            verdict: None,
            work: AppCallWork::default(),
            inspection: None,
        }
    }
}

#[derive(Default, Debug, Deserialize, Serialize)]
pub struct AppCallWork {
    pub keys: usize,
    pub turns: usize,
    pub ticket_visits: usize,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct AppCallInspection<T = AppCallTurn> {
    pub calls: Vec<AppCallRecord>,
    pub turns: Vec<T>,
}

/// A turn recorded by the resident, whose build can select additional inputs.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct AppCallTurn {
    pub index: u64,
    pub cause: AppCallCause,
    pub reads: Vec<Read>,
    pub writes: Vec<Write>,
    pub verdict: Verdict,
    pub released: Vec<Ticket>,
    pub cancelled: Vec<Ticket>,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(untagged)]
pub enum AppCallCause {
    Engine(Cause),
    Native(NativeCause),
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub enum NativeCause {
    Event(NativeInput),
}

// Read the event kind as recorded by the resident. The reader may have a
// different selection of native kinds.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub enum NativeInput {
    Native {
        target: Target,
        kind: String,
        request: u64,
        value: String,
    },
    Submit {
        target: Target,
    },
}

#[derive(Debug, Deserialize, Serialize)]
pub struct AppCallRecord {
    pub ticket: Ticket,
    pub target: String,
    pub source: String,
    /// The settlement message, including the cause of an invalid reply.
    pub settled: Option<String>,
}
