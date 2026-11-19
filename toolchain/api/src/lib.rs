//! Content-addressed web toolchain records (LLP 1172.025 A1).
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct File {
    pub sha256: String,
    pub bytes: u64,
    pub executable: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub version: u32,
    pub commit: String,
    pub target: String,
    pub files: BTreeMap<String, File>,
    pub component: Component,
    pub parts: BTreeMap<String, Part>,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Component {
    Core,
    Javascript,
    Browser,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Part {
    pub sha256: String,
    pub archive_bytes: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    Hostless,
    WebBuild,
    Browser,
}
#[derive(Clone, Debug)]
pub struct Pack {
    pub directory: PathBuf,
    pub commit: String,
    pub target: String,
    pub origin: PathBuf,
}
#[derive(Clone, Debug)]
pub struct Fetch {
    pub hash: String,
    pub origin: String,
    pub cache: PathBuf,
    pub target: String,
}
#[derive(Clone, Debug, Serialize)]
pub struct Packed {
    pub hash: String,
    pub raw_bytes: u64,
    pub archive_bytes: u64,
    pub files: BTreeMap<String, (u64, u64)>,
}
#[derive(Clone, Debug, Serialize)]
pub struct Installed {
    pub directory: PathBuf,
    pub fetched_bytes: u64,
}
#[derive(Debug)]
pub struct Refusal {
    pub code: &'static str,
    pub reason: String,
    /// What clears it, where the refusal knows; one without is given the general remedy.
    pub remedy: Option<String>,
}
impl Refusal {
    pub fn new(code: &'static str, reason: impl ToString) -> Self {
        let (reason, remedy) = (reason.to_string(), None);
        Self {
            code,
            reason,
            remedy,
        }
    }
}
impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let general = "repair the input or refetch the pinned archive";
        let remedy = self.remedy.as_deref().unwrap_or(general);
        write!(f, "{}: {}; {remedy}", self.code, self.reason)
    }
}
impl std::error::Error for Refusal {}
pub type Result<T> = std::result::Result<T, Refusal>;

/// The signed directory stream pointer (LLP 1172.025.001).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ReleaseHead {
    pub sequence: u64,
    pub signed_at: u64,
    pub target: String,
    pub commit: String,
    pub record_sha256: String,
    pub core_sha256: String,
    pub signature: String,
}

/// The floor persisted in the same app manifest write as its toolchain pin.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ReleaseReceipt {
    pub sequence: u64,
    pub head_sha256: String,
    pub signed_at: u64,
}
