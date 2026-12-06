//! C ABI and JNI entry points over one session's loopback listeners, for the Apple and
//! Android adapters (LLP 1172.008 E2/E9, P12).
//!
//! A session is an opaque heap handle the adapter creates and frees exactly once; no
//! state outlives it and none is process-wide. Arguments and results are typed values:
//! a host code (`LoopbackHost`), a port, a listener record, a status. The handle's
//! session sits behind a mutex, so concurrent calls on one live handle are safe; the
//! adapter guarantees no call is in flight when it frees the handle.
//! `swift/include/exact_local_server.h` declares the C ABI below.
#![allow(unsafe_code)]

use crate::{LocalServerError, LocalServerSession, LoopbackHost};
use std::ffi::c_void;
use std::net::SocketAddr;
use std::sync::{Mutex, PoisonError};

/// Result of every C ABI and JNI call; JNI returns it negated where a value is expected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum ExactLocalServerStatus {
    Ok = 0,
    NullHandle = 1,
    NonLoopbackHost = 2,
    BindFailed = 3,
    UnknownListener = 4,
    NullRecord = 5,
}

/// One bound listener: its session-scoped id, its port, and its address family (4 or 6).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct ExactListenerRecord {
    pub listener_id: u64,
    pub port: u16,
    pub family: u8,
}

/// One session's listeners, owned by the adapter that created the handle.
pub struct ExactLocalServerHandle {
    session: Mutex<LocalServerSession>,
}

impl ExactLocalServerHandle {
    fn new() -> Self {
        Self {
            session: Mutex::new(LocalServerSession::default()),
        }
    }

    fn bind(&self, host: u8, port: u16) -> Result<ExactListenerRecord, ExactLocalServerStatus> {
        let host = LoopbackHost::from_code(host).ok_or(ExactLocalServerStatus::NonLoopbackHost)?;
        let mut session = self.session.lock().unwrap_or_else(PoisonError::into_inner);
        match session.bind_loopback_at(host, port) {
            Ok((listener_id, addr)) => Ok(ExactListenerRecord {
                listener_id,
                port: addr.port(),
                family: match addr {
                    SocketAddr::V4(_) => 4,
                    SocketAddr::V6(_) => 6,
                },
            }),
            Err(LocalServerError::NonLoopbackRefused(_)) => {
                Err(ExactLocalServerStatus::NonLoopbackHost)
            }
            Err(_) => Err(ExactLocalServerStatus::BindFailed),
        }
    }

    fn port(&self, listener_id: u64) -> Option<u16> {
        let session = self.session.lock().unwrap_or_else(PoisonError::into_inner);
        session.listener_addr(listener_id).map(|addr| addr.port())
    }

    fn close(&self, listener_id: u64) -> ExactLocalServerStatus {
        let mut session = self.session.lock().unwrap_or_else(PoisonError::into_inner);
        if session.close_listener(listener_id) {
            ExactLocalServerStatus::Ok
        } else {
            ExactLocalServerStatus::UnknownListener
        }
    }
}

impl Drop for ExactLocalServerHandle {
    fn drop(&mut self) {
        self.session
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .destroy();
    }
}

/// Creates a session handle; free it once with `exact_local_server_session_destroy`.
#[no_mangle]
pub extern "C" fn exact_local_server_session_create() -> *mut ExactLocalServerHandle {
    Box::into_raw(Box::new(ExactLocalServerHandle::new()))
}

/// Binds a loopback listener (`host`: 0 = `127.0.0.1`, 1 = `::1`, 2 = `localhost`) and
/// writes its record to `out`.
///
/// # Safety
/// `handle` is null or a live handle from `exact_local_server_session_create`; `out` is
/// null or valid for one write.
#[no_mangle]
pub unsafe extern "C" fn exact_local_server_bind_loopback(
    handle: *const ExactLocalServerHandle,
    host: u8,
    port: u16,
    out: *mut ExactListenerRecord,
) -> ExactLocalServerStatus {
    let Some(handle) = (unsafe { handle.as_ref() }) else {
        return ExactLocalServerStatus::NullHandle;
    };
    let Some(out) = (unsafe { out.as_mut() }) else {
        return ExactLocalServerStatus::NullRecord;
    };
    match handle.bind(host, port) {
        Ok(record) => {
            *out = record;
            ExactLocalServerStatus::Ok
        }
        Err(status) => status,
    }
}

/// Closes one listener of the session.
///
/// # Safety
/// `handle` is null or a live handle from `exact_local_server_session_create`.
#[no_mangle]
pub unsafe extern "C" fn exact_local_server_close_listener(
    handle: *const ExactLocalServerHandle,
    listener_id: u64,
) -> ExactLocalServerStatus {
    match unsafe { handle.as_ref() } {
        Some(handle) => handle.close(listener_id),
        None => ExactLocalServerStatus::NullHandle,
    }
}

/// Frees the handle in `*slot`, closing every listener, and nulls the slot; a null slot
/// or a nulled handle is a no-op, so destroying twice through one slot frees once.
///
/// # Safety
/// `slot` is null or valid for a read and a write, and holds null or a live handle that
/// no other thread is using.
#[no_mangle]
pub unsafe extern "C" fn exact_local_server_session_destroy(
    slot: *mut *mut ExactLocalServerHandle,
) {
    let Some(slot) = (unsafe { slot.as_mut() }) else {
        return;
    };
    let handle = std::mem::replace(slot, std::ptr::null_mut());
    if !handle.is_null() {
        drop(unsafe { Box::from_raw(handle) });
    }
}

/// JNI: creates a session handle (0 never names a handle).
#[no_mangle]
pub extern "system" fn Java_exact_modules_exact_1local_1server_JniLocalServerBridge_nativeCreateSession(
    _env: *mut c_void,
    _this: *mut c_void,
) -> i64 {
    exact_local_server_session_create() as i64
}

/// JNI: binds a loopback listener; its id (> 0), or a status negated.
///
/// # Safety
/// `handle` is 0 or a live handle from `nativeCreateSession`.
#[no_mangle]
pub unsafe extern "system" fn Java_exact_modules_exact_1local_1server_JniLocalServerBridge_nativeBindLoopback(
    _env: *mut c_void,
    _this: *mut c_void,
    handle: i64,
    host: i32,
    port: i32,
) -> i64 {
    let Some(handle) = (unsafe { (handle as *const ExactLocalServerHandle).as_ref() }) else {
        return -(ExactLocalServerStatus::NullHandle as i64);
    };
    let (Ok(host), Ok(port)) = (u8::try_from(host), u16::try_from(port)) else {
        return -(ExactLocalServerStatus::BindFailed as i64);
    };
    match handle.bind(host, port) {
        Ok(record) => record.listener_id as i64,
        Err(status) => -(status as i64),
    }
}

/// JNI: the port listener `listener_id` is bound to, or a status negated.
///
/// # Safety
/// `handle` is 0 or a live handle from `nativeCreateSession`.
#[no_mangle]
pub unsafe extern "system" fn Java_exact_modules_exact_1local_1server_JniLocalServerBridge_nativeListenerPort(
    _env: *mut c_void,
    _this: *mut c_void,
    handle: i64,
    listener_id: i64,
) -> i32 {
    let Some(handle) = (unsafe { (handle as *const ExactLocalServerHandle).as_ref() }) else {
        return -(ExactLocalServerStatus::NullHandle as i32);
    };
    match u64::try_from(listener_id)
        .ok()
        .and_then(|id| handle.port(id))
    {
        Some(port) => i32::from(port),
        None => -(ExactLocalServerStatus::UnknownListener as i32),
    }
}

/// JNI: closes one listener; the status.
///
/// # Safety
/// `handle` is 0 or a live handle from `nativeCreateSession`.
#[no_mangle]
pub unsafe extern "system" fn Java_exact_modules_exact_1local_1server_JniLocalServerBridge_nativeCloseListener(
    _env: *mut c_void,
    _this: *mut c_void,
    handle: i64,
    listener_id: i64,
) -> i32 {
    match unsafe { (handle as *const ExactLocalServerHandle).as_ref() } {
        Some(handle) => match u64::try_from(listener_id) {
            Ok(id) => handle.close(id) as i32,
            Err(_) => ExactLocalServerStatus::UnknownListener as i32,
        },
        None => ExactLocalServerStatus::NullHandle as i32,
    }
}

/// JNI: frees a handle; 0 is a no-op. The adapter zeroes its copy under its write lock.
///
/// # Safety
/// `handle` is 0 or a live handle from `nativeCreateSession` that no other thread is using.
#[no_mangle]
pub unsafe extern "system" fn Java_exact_modules_exact_1local_1server_JniLocalServerBridge_nativeDestroySession(
    _env: *mut c_void,
    _this: *mut c_void,
    handle: i64,
) {
    let mut slot = handle as *mut ExactLocalServerHandle;
    unsafe { exact_local_server_session_destroy(&mut slot) };
}
