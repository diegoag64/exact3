//! Development reads for `show` and `wait --state`: the screen's text, and the committed
//! values of root state paths in the persisted text form. Generic over the engine, so an
//! app that never asks links none of it.
use super::*;
use exact_runner::runner::persist;
impl<S: Answering> Interim<S> {
    #[cfg(feature = "state-schema")]
    pub fn state_schema(&self) -> Result<String, String> {
        self.read_development(|_, plan, _| persist::state_schema(plan))
    }

    /// The active screen's text, in the scene's reading order, for development sessions.
    pub fn screen(&self) -> Result<Vec<String>, String> {
        let tables = self
            .walk()?
            .ok_or("open the app before reading the screen")?;
        let mut producer = exact_scene::Producer::new(1, 1)?;
        producer.walked(tables)?;
        let scene = producer.snapshot();
        Ok(scene
            .reading_order()
            .into_iter()
            .filter_map(|node| {
                scene
                    .row::<exact_scene::Text>(node)
                    .map(|(_, text)| text.clone())
            })
            .collect())
    }
    /// The committed value of each named root state, in the persisted text form.
    pub fn state(&self, paths: &[String]) -> Result<Vec<String>, String> {
        let runner = self
            .runner
            .as_ref()
            .ok_or("open the app before reading its state")?;
        paths
            .iter()
            .map(|path| {
                let value = runner.slot(path).ok_or_else(|| {
                    format!("state `{path}` is not declared by the running app; reopen it")
                })?;
                let mut text = String::new();
                persist::encode(value, &mut text);
                Ok(text)
            })
            .collect()
    }
}
