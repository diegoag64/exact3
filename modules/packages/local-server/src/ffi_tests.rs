//! The C ABI and JNI entry points, called from Rust as the adapters call them.
#![allow(unsafe_code)]

use crate::ffi::*;
use std::net::{SocketAddr, TcpStream};
use std::ptr;

fn connects(port: u16, v6: bool) -> bool {
    let addr: SocketAddr = if v6 {
        format!("[::1]:{port}").parse().unwrap()
    } else {
        format!("127.0.0.1:{port}").parse().unwrap()
    };
    TcpStream::connect(addr).is_ok()
}

#[test]
fn the_c_abi_binds_closes_and_frees_one_session_through_its_slot() {
    let mut handle = exact_local_server_session_create();
    assert!(!handle.is_null());
    let mut v4 = ExactListenerRecord::default();
    let status = unsafe { exact_local_server_bind_loopback(handle, 0, 0, &mut v4) };
    assert_eq!(status, ExactLocalServerStatus::Ok);
    assert_eq!((v4.listener_id, v4.family), (1, 4));
    assert!(v4.port > 0 && connects(v4.port, false));

    let mut named = ExactListenerRecord::default();
    let status = unsafe { exact_local_server_bind_loopback(handle, 2, 0, &mut named) };
    assert_eq!(status, ExactLocalServerStatus::Ok);
    assert_eq!(
        (named.listener_id, named.family),
        (2, 4),
        "localhost binds 127.0.0.1"
    );

    let mut v6 = ExactListenerRecord::default();
    match unsafe { exact_local_server_bind_loopback(handle, 1, 0, &mut v6) } {
        ExactLocalServerStatus::Ok => {
            assert_eq!(v6.family, 6);
            assert!(connects(v6.port, true));
        }
        // A host without an IPv6 loopback interface refuses the bind, by status.
        status => assert_eq!(status, ExactLocalServerStatus::BindFailed),
    }

    let mut untouched = ExactListenerRecord::default();
    for code in [3u8, 255] {
        let status = unsafe { exact_local_server_bind_loopback(handle, code, 0, &mut untouched) };
        assert_eq!(status, ExactLocalServerStatus::NonLoopbackHost);
    }
    assert_eq!(untouched, ExactListenerRecord::default());
    let status = unsafe { exact_local_server_bind_loopback(handle, 0, 0, ptr::null_mut()) };
    assert_eq!(status, ExactLocalServerStatus::NullRecord);
    let status = unsafe { exact_local_server_bind_loopback(ptr::null(), 0, 0, &mut untouched) };
    assert_eq!(status, ExactLocalServerStatus::NullHandle);

    let status = unsafe { exact_local_server_close_listener(handle, v4.listener_id) };
    assert_eq!(status, ExactLocalServerStatus::Ok);
    assert!(!connects(v4.port, false));
    let status = unsafe { exact_local_server_close_listener(handle, v4.listener_id) };
    assert_eq!(status, ExactLocalServerStatus::UnknownListener);
    let status = unsafe { exact_local_server_close_listener(ptr::null(), 1) };
    assert_eq!(status, ExactLocalServerStatus::NullHandle);

    unsafe { exact_local_server_session_destroy(&mut handle) };
    assert!(handle.is_null(), "destroy nulls the slot");
    assert!(
        !connects(named.port, false),
        "destroy closes every listener"
    );
    unsafe { exact_local_server_session_destroy(&mut handle) };
    unsafe { exact_local_server_session_destroy(ptr::null_mut()) };
}

#[test]
fn two_handles_are_two_sessions() {
    let mut a = exact_local_server_session_create();
    let mut b = exact_local_server_session_create();
    let (mut ra, mut rb) = (
        ExactListenerRecord::default(),
        ExactListenerRecord::default(),
    );
    unsafe {
        assert_eq!(
            exact_local_server_bind_loopback(a, 0, 0, &mut ra),
            ExactLocalServerStatus::Ok
        );
        assert_eq!(
            exact_local_server_bind_loopback(b, 0, 0, &mut rb),
            ExactLocalServerStatus::Ok
        );
        assert_eq!((ra.listener_id, rb.listener_id), (1, 1));
        assert_eq!(
            exact_local_server_close_listener(b, 2),
            ExactLocalServerStatus::UnknownListener
        );
        exact_local_server_session_destroy(&mut a);
    }
    assert!(!connects(ra.port, false));
    assert!(connects(rb.port, true) || connects(rb.port, false));
    unsafe { exact_local_server_session_destroy(&mut b) };
}

#[test]
fn concurrent_binds_on_one_handle_get_distinct_listeners() {
    let mut handle = exact_local_server_session_create();
    let shared = handle as usize;
    let ids: Vec<u64> = (0..8)
        .map(|_| {
            std::thread::spawn(move || {
                let mut record = ExactListenerRecord::default();
                let h = shared as *const ExactLocalServerHandle;
                let status = unsafe { exact_local_server_bind_loopback(h, 0, 0, &mut record) };
                assert_eq!(status, ExactLocalServerStatus::Ok);
                record.listener_id
            })
        })
        .collect::<Vec<_>>()
        .into_iter()
        .map(|t| t.join().unwrap())
        .collect();
    let mut sorted = ids.clone();
    sorted.sort_unstable();
    assert_eq!(sorted, (1..=8).collect::<Vec<u64>>(), "{ids:?}");
    unsafe { exact_local_server_session_destroy(&mut handle) };
}

#[test]
fn the_jni_entry_points_take_and_return_only_primitives() {
    let env = ptr::null_mut();
    let this = ptr::null_mut();
    let handle =
        Java_exact_modules_exact_1local_1server_JniLocalServerBridge_nativeCreateSession(env, this);
    assert_ne!(handle, 0);
    unsafe {
        let id = Java_exact_modules_exact_1local_1server_JniLocalServerBridge_nativeBindLoopback(
            env, this, handle, 0, 0,
        );
        assert_eq!(id, 1);
        let port = Java_exact_modules_exact_1local_1server_JniLocalServerBridge_nativeListenerPort(
            env, this, handle, id,
        );
        assert!(port > 0 && connects(port as u16, false));
        let bad_host =
            Java_exact_modules_exact_1local_1server_JniLocalServerBridge_nativeBindLoopback(
                env, this, handle, 7, 0,
            );
        assert_eq!(bad_host, -(ExactLocalServerStatus::NonLoopbackHost as i64));
        let bad_port =
            Java_exact_modules_exact_1local_1server_JniLocalServerBridge_nativeBindLoopback(
                env, this, handle, 0, 70_000,
            );
        assert_eq!(bad_port, -(ExactLocalServerStatus::BindFailed as i64));
        let no_handle =
            Java_exact_modules_exact_1local_1server_JniLocalServerBridge_nativeBindLoopback(
                env, this, 0, 0, 0,
            );
        assert_eq!(no_handle, -(ExactLocalServerStatus::NullHandle as i64));
        let unknown =
            Java_exact_modules_exact_1local_1server_JniLocalServerBridge_nativeListenerPort(
                env, this, handle, 9,
            );
        assert_eq!(unknown, -(ExactLocalServerStatus::UnknownListener as i32));
        let closed =
            Java_exact_modules_exact_1local_1server_JniLocalServerBridge_nativeCloseListener(
                env, this, handle, id,
            );
        assert_eq!(closed, ExactLocalServerStatus::Ok as i32);
        assert!(!connects(port as u16, false));
        let again =
            Java_exact_modules_exact_1local_1server_JniLocalServerBridge_nativeCloseListener(
                env, this, handle, id,
            );
        assert_eq!(again, ExactLocalServerStatus::UnknownListener as i32);
        Java_exact_modules_exact_1local_1server_JniLocalServerBridge_nativeDestroySession(
            env, this, 0,
        );
        Java_exact_modules_exact_1local_1server_JniLocalServerBridge_nativeDestroySession(
            env, this, handle,
        );
    }
}
