//! The selected vector catalogue reads a plan identity without a development source map.
use super::*;
impl<S: Answering> Interim<S> {
    pub fn vector_site(&self, id: u32) -> Option<u32> {
        self.runner.as_ref()?.site_of(id).map(|s| s.0 .0)
    }

    pub fn vector_layout<R>(
        &mut self,
        read: impl FnOnce(&Kernel, &[(u64, String)], &[(u64, u32)], &dyn Fn(u32) -> Option<u32>) -> R,
    ) -> Result<R, String> {
        self.layout()?;
        let r = self
            .runner
            .as_ref()
            .ok_or("open the vector app before publishing its scene")?;
        Ok(read(r.kernel(), &self.at.visits, &self.at.routes, &|id| {
            r.site_of(id).map(|s| s.0 .0)
        }))
    }
}
