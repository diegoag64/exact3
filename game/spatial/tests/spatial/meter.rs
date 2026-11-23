//! Only the test's registered capability holds the key to work history.
use super::*;
use exact_game_core::engine::EngineKey;
use std::any::Any;
struct Meter(EngineKey);
impl Capability for Meter {
    fn name(&self) -> &'static str {
        "spatial-test-meter"
    }
    fn checkpoint(&self) -> Box<dyn Any> {
        Box::new(())
    }
    fn restore(&mut self, _: &dyn Any) {}
    fn save(&self, _: &mut data::Writer) {}
    fn load(&mut self, _: &mut data::Reader) -> Result<(), data::DecodeError> {
        Ok(())
    }
    fn checkpoint_cost(&self) -> Cost {
        Cost::Bytes(0)
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
pub fn register<G: Grid>(r: Registration) -> Registration {
    spatial::register::<G>(r).capability(None, |key| Box::new(Meter(key)))
}
pub fn work(w: &World) -> spatial::Work {
    spatial::work(w, &w.capability::<Meter>().0)
}
pub fn reset_work(w: &World) {
    spatial::reset_work(w, &w.capability::<Meter>().0);
}
