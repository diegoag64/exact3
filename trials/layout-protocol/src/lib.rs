//! Track A's preparation. No author sessions are launched here.
use exact_kernel::{Kernel, MonospaceMeasurer};
use exact_plan::{Plan, Value};
use exact_runner::{DataError, DataSource, Viewport};

pub use contract_lower::layout_trial::{apply, Arm};

pub struct NoData;
impl DataSource for NoData {
    fn query(&mut self, name: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(name.into()))
    }
}

pub fn boot(plan: Plan, url: &str, width: f32) -> Result<Kernel, String> {
    let viewport = Viewport {
        width: width.into(),
        height: 844.,
        ..Default::default()
    };
    let r =
        exact_runner::runner::Runner::boot(plan, NoData, Kernel::with_monospace(), viewport, url)
            .map_err(|e| format!("{e:?}"))?;
    Ok(r.kernel().rehydrate(Box::new(MonospaceMeasurer::default())))
}

pub mod platform;

pub mod migration;

pub mod draw;

pub mod isolation;

pub mod rewrite;

pub mod model;
