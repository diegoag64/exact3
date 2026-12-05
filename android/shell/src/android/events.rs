// The NDK stores the source class in the low byte. Match the source bits even
// when a device reports a combination that is not a named Source variant.
pub(crate) const CONTROLLER_SOURCE_BITS: i32 = 0x0100_0600;
#[cfg(target_os = "android")]
const _: () = {
    use ndk_sys::{
        AINPUT_SOURCE_CLASS_MASK, AINPUT_SOURCE_DPAD, AINPUT_SOURCE_GAMEPAD, AINPUT_SOURCE_JOYSTICK,
    };
    assert!(
        CONTROLLER_SOURCE_BITS as u32
            == (AINPUT_SOURCE_DPAD | AINPUT_SOURCE_GAMEPAD | AINPUT_SOURCE_JOYSTICK)
                & !AINPUT_SOURCE_CLASS_MASK
    );
};

// Expand the same field reads for NDK events and host-side event doubles.
macro_rules! decode_motion {
    ($event:expr, $input:expr) => {{
        use $crate::boundary::handlers;
        let event = $event;
        let action = handlers::MotionAction::new(
            event.action().into(),
            event.pointer_index(),
            event.flags().0,
        );
        let mut input = $input;
        let mut accepted = false;
        for moment in event.history() {
            accepted |= handlers::motion(
                handlers::MotionAction::MOVE,
                moment.event_time() as u64,
                moment.pointers().map(|p| (p.pointer_id(), p.x(), p.y())),
                &mut input,
            );
        }
        accepted
            | handlers::motion(
                action,
                event.event_time() as u64,
                event.pointers().map(|p| (p.pointer_id(), p.x(), p.y())),
                input,
            )
    }};
}

macro_rules! decode_key {
    ($event:expr, $claims_key:expr, $input:expr) => {{
        use $crate::{Input, KeySample, Phase};
        let event = $event;
        let source: i32 = event.source().into();
        let action: i32 = event.action().into();
        let phase = match action {
            0 => Some(Phase::Down),
            1 if event.flags().cancelled() => Some(Phase::Cancel),
            1 => Some(Phase::Up),
            _ => None,
        };
        source & $crate::events::CONTROLLER_SOURCE_BITS == 0
            && phase.is_some_and(|phase| {
                let code = event.key_code().into();
                let repeat_count = event.repeat_count();
                (phase != Phase::Down || repeat_count > 0 || $claims_key(code))
                    && $input(Input::Key(KeySample {
                        device: event.device_id(),
                        code,
                        scan_code: event.scan_code(),
                        phase,
                        at_ns: event.event_time() as u64,
                        repeat_count,
                    }))
            })
    }};
}

#[cfg(test)]
pub(crate) use {decode_key, decode_motion};

#[cfg(target_os = "android")]
mod java {
    use jni::errors::{Error, Result};
    use jni::objects::JObject;
    use jni::sys::jboolean;
    use jni::Env;
    use ndk::event::{KeyEvent, MotionEvent};
    use ndk_sys::*;
    use std::ptr::NonNull;

    struct Event(NonNull<AInputEvent>);

    impl Event {
        fn new(raw: *const AInputEvent, source: &'static str) -> Result<Self> {
            NonNull::new(raw.cast_mut())
                .map(Self)
                .ok_or(Error::NullPtr(source))
        }
    }

    impl Drop for Event {
        fn drop(&mut self) {
            unsafe { AInputEvent_release(self.0.as_ptr()) };
        }
    }

    pub(crate) fn motion(
        env: &mut Env<'_>,
        java: &JObject<'_>,
        input: impl FnMut(crate::input::MotionInput) -> bool,
    ) -> Result<jboolean> {
        let raw = unsafe { AMotionEvent_fromJava(env.get_raw().cast(), java.as_raw().cast()) };
        let event = Event::new(raw, "AMotionEvent_fromJava")?;
        let motion = unsafe { MotionEvent::from_ptr(event.0) };
        Ok(decode_motion!(motion, input) as jboolean)
    }

    pub(crate) fn key(
        env: &mut Env<'_>,
        java: &JObject<'_>,
        claims_key: impl FnOnce(i32) -> bool,
        input: impl FnOnce(crate::Input) -> bool,
    ) -> Result<jboolean> {
        let raw = unsafe { AKeyEvent_fromJava(env.get_raw().cast(), java.as_raw().cast()) };
        let event = Event::new(raw, "AKeyEvent_fromJava")?;
        let key = unsafe { KeyEvent::from_ptr(event.0) };
        Ok(decode_key!(key, claims_key, input) as jboolean)
    }
}

#[cfg(target_os = "android")]
pub(crate) use java::{key, motion};
