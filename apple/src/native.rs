//! Optional typed native input; no platform call waits for the engine.
use super::*;
use exact_scene::{NativeDecision, NativeEvent};
/// # Safety
/// Session and target are live; value contains len readable UTF-8 bytes.
#[cfg(not(exact_canvas_field_events))]
#[cfg_attr(any(not(feature = "captured-archive"), exact_apple_canvas), no_mangle)]
pub unsafe extern "C" fn exact_session_native(
    raw: *mut c_void,
    target: *const Target,
    kind: u32,
    request: u64,
    value: *const u8,
    len: usize,
) -> bool {
    let s = &mut *raw.cast::<Session>();
    let result = (|| {
        let kind =
            NativeEvent::of(kind).ok_or("unknown native event; regenerate the scene table")?;
        let engine = s.engine()?;
        if let Some(check) = engine.engine.key_payload_bound() {
            check(kind, len)?;
        }
        let value = if len == 0 {
            String::new()
        } else {
            std::str::from_utf8(slice::from_raw_parts(value, len))
                .map_err(|e| e.to_string())?
                .into()
        };
        match engine.post(Event::Native {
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
#[cfg_attr(any(not(feature = "captured-archive"), exact_apple_canvas), no_mangle)]
pub unsafe extern "C" fn exact_session_native_decision(
    raw: *mut c_void,
    out: *mut NativeDecision,
) -> bool {
    let s = &mut *raw.cast::<Session>();
    match s.engine() {
        Ok(e) => {
            *out = e.engine.native_decision();
            true
        }
        Err(_) => false,
    }
}
