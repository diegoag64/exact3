//! Long work retained by the session, independently of its starting connection.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OpenVerdict {
    pub result: serde_json::Value,
    pub text: String,
    pub findings: Vec<exact_session_host::Diagnostic>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WorkHandle {
    pub handle: String,
    pub kind: String,
    pub host: String,
    pub url: String,
    pub started_at_ms: u64,
    /// running, passed, or refused; refused retains the blocking form's verdict.
    pub state: String,
    pub stage: String,
    pub stage_elapsed_ms: u64,
    pub verdict: Option<OpenVerdict>,
}
