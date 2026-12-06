//! Byte arguments a host holds in typed buffers (LLP 1172.008 E3).
//!
//! A host that holds a large `Bytes` argument (a 64 MiB PNG) passes it beside the JSON
//! arguments as a `&[u8]`. The door takes each length from the buffer itself and checks
//! it against the field's `max_bytes`; it never sees the bytes as JSON and never holds
//! one value per byte. No JSON argument or reply stands in for a buffer: wherever a
//! `Bytes` value arrives as JSON, it is a byte array.

use crate::lease::{Admission, HostCoordinatorRegistry};
use crate::{CallContext, CallOrigin, DoorError, ModuleDoor};
use exact_module_schema::{OperationDecl, TypeRef};
use serde_json::Value as Json;
use std::collections::BTreeMap;

/// Byte buffers passed beside a call's JSON arguments, by argument name.
pub type ByteArgs<'a> = [(&'a str, &'a [u8])];

impl ModuleDoor {
    /// `admit_call` for an operation whose `Bytes` arguments the host holds in typed
    /// buffers: each named argument must be a top-level `Bytes` field absent from `args`,
    /// named once, and its length, read from the buffer, must be within `max_bytes`.
    #[allow(clippy::too_many_arguments)]
    pub fn admit_call_with_bytes(
        &mut self,
        coordinators: &mut HostCoordinatorRegistry,
        package_id: &str,
        operation_name: &str,
        args: &BTreeMap<String, Json>,
        bytes: &ByteArgs,
        owner: u64,
        origin: CallOrigin,
        user_activation: bool,
        foreground: bool,
    ) -> Result<(CallContext, Admission), DoorError> {
        let call = (package_id, operation_name, args, bytes);
        let gates = (user_activation, foreground, false);
        self.admit_traced(coordinators, call, owner, origin, gates, None, None)
    }
}

/// Checks the typed buffers of a call against `op`'s arguments.
pub(crate) fn validate_byte_args(
    op: &OperationDecl,
    args: &BTreeMap<String, Json>,
    bytes: &ByteArgs,
) -> Result<(), DoorError> {
    for &(name, buffer) in bytes {
        let refuse = |reason: String| DoorError::InvalidArgument {
            field: name.into(),
            reason,
        };
        let field = op.args.iter().find(|f| f.name == name);
        let Some(TypeRef::Bytes { max_bytes }) = field.map(|f| &f.ty) else {
            return Err(refuse(
                "a byte buffer is passed only for a bytes argument".into(),
            ));
        };
        if args.contains_key(name) || bytes.iter().filter(|(n, _)| *n == name).count() > 1 {
            return Err(refuse("passed more than once".into()));
        }
        if let Some(limit) = max_bytes.filter(|limit| buffer.len() > *limit as usize) {
            let len = buffer.len();
            return Err(refuse(format!(
                "byte length {len} exceeds max_bytes {limit}"
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "bytes_tests.rs"]
mod tests;
