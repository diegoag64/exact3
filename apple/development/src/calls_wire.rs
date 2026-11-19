//! The framed request and reply between a resident simulator and its session's carrier.
use exact_engine_api::{Call, CapabilityInfo, Reply, Ticket, Turn, Verdict};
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
#[derive(Default, Deserialize, Serialize)]
pub struct AppCallExchange {
    pub released: Vec<Call<CapabilityInfo>>,
    pub cancelled: Vec<Ticket>,
    pub verdict: Option<Verdict>,
    pub work: AppCallWork,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inspection: Option<AppCallInspection>,
}

#[derive(Default, Debug, Deserialize, Serialize)]
pub struct AppCallWork {
    pub keys: usize,
    pub turns: usize,
    pub ticket_visits: usize,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct AppCallInspection {
    pub calls: Vec<AppCallRecord>,
    pub turns: Vec<Turn>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct AppCallRecord {
    pub ticket: Ticket,
    pub target: String,
    pub source: String,
    pub settled: Option<String>,
}
