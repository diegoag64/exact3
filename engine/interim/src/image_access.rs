use super::*;
// Optional image code supplies the closures; no image type enters the core engine.
impl<S: Answering> Interim<S> {
    pub fn image_read<R>(&self, read: impl FnOnce(&Kernel, &[(u64, String)]) -> R) -> Option<R> {
        self.runner
            .as_ref()
            .map(|r| read(r.kernel(), &self.at.visits))
    }
    pub fn image_layout<R>(
        &mut self,
        read: impl FnOnce(&Kernel, &[(u64, String)]) -> R,
    ) -> Result<R, String> {
        self.layout()?;
        self.image_read(read)
            .ok_or_else(|| "open the image app before taking its scene".into())
    }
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
