//! Optional typed native input; no platform call waits for the engine.
use super::*;

#[doc(hidden)]
#[macro_export]
macro_rules! native_entries {
    ($prefix:literal, $engine:ty) => {
        use exact_scene::{NativeDecision, NativeEvent};
        /// # Safety
        /// Session and target are live; value contains len readable UTF-8 bytes.
        #[export_name = concat!($prefix, "native")]
        pub unsafe extern "C" fn exact_session_native(
            raw: *mut c_void,
            target: *const Target,
            kind: u32,
            request: u64,
            value: *const u8,
            len: usize,
        ) -> bool {
            let s = &mut *raw.cast::<$crate::captured_session::Session<$engine>>();
            let result = (|| {
                let kind = NativeEvent::of(kind)
                    .ok_or("unknown native event; regenerate the scene table")?;
                let value = if len == 0 {
                    String::new()
                } else {
                    std::str::from_utf8(slice::from_raw_parts(value, len))
                        .map_err(|e| e.to_string())?
                        .into()
                };
                match s.engine()?.post(Event::Native {
                    target: *target,
                    kind,
                    request,
                    value,
                }) {
                    Verdict::Queued => Ok(()),
                    v => Err(format!("native input {v:?}; inspect the event record")),
                }
            })();
            s.record(result)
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
