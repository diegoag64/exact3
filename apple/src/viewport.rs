use super::*;

/// # Safety
/// The session is live and exclusive.
#[cfg_attr(any(not(feature = "captured-archive"), exact_apple_canvas), no_mangle)]
pub unsafe extern "C" fn exact_session_resize_with_insets(
    raw: *mut c_void,
    width: f32,
    height: f32,
    font: f32,
    insets: SafeAreaInsets,
) -> i32 {
    let s = &mut *raw.cast::<Session>();
    let result = s.engine().and_then(|e| {
        let viewport = Viewport { width, height, font };
        match e.engine.resize_with_insets(viewport, insets) {
            Verdict::Accepted => Ok(1),
            Verdict::Idle => Ok(0),
            verdict => Err(format!(
                "viewport update {verdict:?}; supply finite dimensions and insets and check viewport resources"
            )),
        }
    });
    match result {
        Ok(0) => 0,
        Ok(status) => {
            s.record(Ok(()));
            status
        }
        Err(error) => {
            s.record(Err(error));
            -1
        }
    }
}

/// # Safety
/// The session is live and exclusive.
#[cfg_attr(any(not(feature = "captured-archive"), exact_apple_canvas), no_mangle)]
pub unsafe extern "C" fn exact_session_viewport_cover(raw: *mut c_void) -> bool {
    (*raw.cast::<Session>())
        .engine
        .as_ref()
        .is_some_and(|e| e.engine.viewport_cover())
}

/// # Safety
/// The session is live and exclusive.
#[cfg_attr(any(not(feature = "captured-archive"), exact_apple_canvas), no_mangle)]
pub unsafe extern "C" fn exact_session_viewport_layout_pass(raw: *mut c_void) -> u64 {
    (*raw.cast::<Session>())
        .engine()
        .map_or(0, |e| e.engine.viewport_layout_pass())
}
