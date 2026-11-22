//! Optional typed native input; no platform call waits for the engine.
use super::*;
use exact_scene::NativeEvent;

/// # Safety
/// Value contains len readable UTF-8 bytes.
#[doc(hidden)]
pub unsafe fn native_input(
    target: Target,
    kind: u32,
    request: u64,
    value: *const u8,
    len: usize,
) -> Result<Event, String> {
    let kind = NativeEvent::of(kind).ok_or("unknown native event; regenerate the scene table")?;
    let value = if len == 0 {
        String::new()
    } else {
        super::read(value, len)?.into()
    };
    Ok(Event::Native {
        target,
        kind,
        request,
        value,
    })
}

#[doc(hidden)]
#[macro_export]
macro_rules! native_entries {
    ($prefix:literal, $engine:ty) => {
        use exact_scene::NativeDecision;

        /// # Safety
        /// Session is exclusive. The target and identity are live and value is readable for len.
        #[export_name = concat!($prefix, "native")]
        pub unsafe extern "C" fn exact_session_native(
            raw: *mut c_void,
            target: *const Target,
            identity: *const ShownIdentity,
            kind: u32,
            request: u64,
            value: *const u8,
            len: usize,
            queued: *mut bool,
        ) -> bool {
            let s = &mut *raw.cast::<$crate::captured_session::Session<$engine>>();
            *queued = false;
            let target = *target;
            let verdict = $crate::captured_session::native_input(target, kind, request, value, len)
                .and_then(|input| {
                    Ok(s.engine()?.engine.post_shown(
                        *identity,
                        target.revision,
                        target.generation,
                        input,
                    ))
                });
            match verdict {
                Ok(Verdict::Queued) => {
                    *queued = true;
                    true
                }
                Ok(Verdict::WrongSession | Verdict::StaleGeneration) => true,
                Ok(v) => s.record(Err(format!("native input {v:?}; inspect the event record"))),
                Err(error) => s.record(Err(error)),
            }
        }

        /// # Safety
        /// Session is live; output is writable for one typed decision.
        #[export_name = concat!($prefix, "native_decision")]
        pub unsafe extern "C" fn exact_session_native_decision(
            raw: *mut c_void,
            out: *mut NativeDecision,
        ) -> bool {
            let s = &mut *raw.cast::<$crate::captured_session::Session<$engine>>();
            match s.engine() {
                Ok(e) => {
                    *out = e.engine.native_decision();
                    true
                }
                Err(_) => false,
            }
        }
    };
}
