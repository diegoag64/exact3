//! The selected development reader borrows the engine; release never instantiates this call.
use super::*;
impl<S: Answering> Interim<S> {
    pub fn read_development<T>(
        &self,
        read: impl FnOnce(&Runner<S>, &Plan, &Path) -> Result<T, String>,
    ) -> Result<T, String> {
        read(
            self.runner
                .as_ref()
                .ok_or("open a URL before reading development facts")?,
            &self.plan,
            &self.app,
        )
    }

    /// The session number this engine was built with.
    pub fn session(&self) -> u64 {
        self.scene.session()
    }
}
