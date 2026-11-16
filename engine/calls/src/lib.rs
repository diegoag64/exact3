//! App calls (LLP 1172.005 E20): the interim engine's source that issues them ([`AppSources`]),
//! and a carrier's adapter that answers them from an app data crate written against the
//! runner's `DataSource`, so that crate runs unchanged until its sources are a generated table
//! of their own. A host links this crate only when its plan has an app source.
#![forbid(unsafe_code)]
mod source;
use exact_engine_api::{Call, CallFailure, CallFailureKind, Reply};
use exact_runner::{DataError, DataSource, Value};
pub use source::AppSources;

/// An app's data source, answering calls by name. A carrier owns it and runs it off the
/// engine's thread; the engine never holds it, and it holds no engine.
pub struct Adapter<D>(pub D);

impl<D: DataSource> Adapter<D> {
    /// Run the call's function on its arguments and give the reply to deliver.
    pub fn answer<C>(&mut self, call: &Call<C>) -> Reply {
        let args = match Value::from_bytes(&call.args) {
            Ok(Value::List(args)) => args,
            _ => {
                return Reply::Called(Err(CallFailure {
                    kind: CallFailureKind::BadArguments,
                    message: format!("{}: the arguments are not one list value", call.source),
                }))
            }
        };
        Reply::Called(match self.0.query(&call.source, &args) {
            Ok(value) => Ok(value.to_bytes()),
            Err(error) => Err(failure(error)),
        })
    }
}

fn failure(error: DataError) -> CallFailure {
    let kind = match &error {
        DataError::UnknownSource(_) => CallFailureKind::UnknownSource,
        DataError::BadArguments(_) => CallFailureKind::BadArguments,
        _ => CallFailureKind::Unavailable,
    };
    CallFailure {
        kind,
        message: error.to_string(),
    }
}
