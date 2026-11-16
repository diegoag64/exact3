use super::*;
// The catalogue supplies the closures; the core holds no image scene or observations.
impl<S: Answering> Interim<S> {
    /// The image catalogue reads the kernel, current visits and their route identities.
    pub fn image_read<R>(
        &self,
        read: impl FnOnce(&Kernel, &[(u64, String)], &[(u64, u32)]) -> R,
    ) -> Option<R> {
        self.runner
            .as_ref()
            .map(|r| read(r.kernel(), &self.at.visits, &self.at.routes))
    }
    /// Settle layout before the image catalogue publishes its companion scene.
    pub fn image_layout<R>(
        &mut self,
        read: impl FnOnce(&Kernel, &[(u64, String)], &[(u64, u32)]) -> R,
    ) -> Result<R, String> {
        self.layout()?;
        self.image_read(read)
            .ok_or_else(|| "open the image app before taking its scene".into())
    }
    /// Apply validated natural dimensions inside the engine's commit boundary.
    pub fn image_turn(
        &mut self,
        cause: Cause,
        act: impl FnOnce(&mut Kernel) -> Verdict,
    ) -> Verdict {
        self.turn(cause, |e| {
            e.runner
                .as_mut()
                .map_or(Verdict::Ended, |r| act(r.kernel_mut()))
        })
    }
}
