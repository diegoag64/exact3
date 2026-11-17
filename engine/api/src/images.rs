//! Natural image dimensions observed by the platform, posted back to its engine.
use exact_engine_api::{Node, Verdict};
use serde::{Deserialize, Serialize};
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ImageSize {
    pub session: u64,
    pub revision: u64,
    pub node: Node,
    pub generation: u32,
    /// The resolved source shown when this decode was requested. Empty, with zero dimensions,
    /// when the source was cleared: the image's natural size is removed.
    pub source: String,
    pub width: f32,
    pub height: f32,
}
pub trait ImageObservations {
    /// One turn for the changed dimensions in this batch. Equal dimensions return `Idle`
    /// before making a turn; retired identities and changed sources are dropped.
    /// Every record is checked before any dimension changes, and two different dimensions for
    /// one image are `AppRefused`; an entirely stale batch is `Dropped`.
    fn image_sizes(&mut self, sizes: &[ImageSize]) -> Verdict;
}
