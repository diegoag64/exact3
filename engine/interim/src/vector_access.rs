//! The selected vector catalogue reads a plan identity without a development source map.
use super::*;
impl<S: Answering> Interim<S> {
    pub fn vector_site(&self, id: u32) -> Option<u32> {
        self.runner.as_ref()?.site_of(id).map(|s| s.0 .0)
    }
}
