/// Create a queue and hand ownership to the caller as a raw pointer.
///
/// # Safety
/// The result must be released exactly once with `ibex2_queue_destroy`.
#[no_mangle]
pub extern "C" fn ibex2_queue_create() -> *const RuntimeState {
    let state = Arc::new(RuntimeState::new(crate::transport::default_transport()));
    state.acquire_owner();
    Arc::into_raw(state)
}

/// Retain an Arc-backed runtime state for an owning embedder.
///
/// # Safety
/// `queue` must be a live pointer returned by this crate.
#[no_mangle]
pub unsafe extern "C" fn ibex2_queue_retain(queue: *const RuntimeState) -> *const RuntimeState {
    if !queue.is_null() {
        (*queue).acquire_owner();
        Arc::increment_strong_count(queue);
    }
    queue
}

/// # Safety
/// `queue` must come from `ibex2_queue_create` and not have been destroyed.
#[no_mangle]
pub unsafe extern "C" fn ibex2_queue_destroy(queue: *const RuntimeState) {
    if !queue.is_null() {
        let state = Arc::from_raw(queue);
        state.release_owner();
        drop(state);
    }
}

/// Opaque owner for one event-subscription registration.
#[repr(C)]
pub struct Ibex2Subscription {
    subscription: crate::stdlib::events::Subscription,
}

/// Register a host-event callback slot for an adapter.
///
/// # Safety
/// `state` must be a live runtime state and `out_id` must be writable. The
/// returned pointer must be released exactly once with
/// [`ibex2_subscription_destroy`].
#[no_mangle]
pub unsafe extern "C" fn ibex2_subscription_create(
    state: *const RuntimeState,
    out_id: *mut u64,
) -> *mut Ibex2Subscription {
    if out_id.is_null() {
        return std::ptr::null_mut();
    }
    let Some(state) = clone_queue(state) else {
        return std::ptr::null_mut();
    };
    if state.is_shutdown() {
        return std::ptr::null_mut();
    }
    let Some((id, subscription)) = state.subscribe_event() else {
        return std::ptr::null_mut();
    };
    *out_id = id;
    Box::into_raw(Box::new(Ibex2Subscription { subscription }))
}

/// Unsubscribe and release a handle made by [`ibex2_subscription_create`].
///
/// # Safety
/// `subscription` must be null or an unfreed pointer returned by
/// [`ibex2_subscription_create`].
#[no_mangle]
pub unsafe extern "C" fn ibex2_subscription_destroy(subscription: *mut Ibex2Subscription) {
    if !subscription.is_null() {
        drop(Box::from_raw(subscription));
    }
}

struct WebSocketOwner {
    state: Weak<RuntimeState>,
    handle: u64,
}

unsafe fn websocket_input<'a>(data: *const u8, len: usize) -> Result<&'a str, HostError> {
    let bytes = if len == 0 {
        &[]
    } else if data.is_null() {
        return Err(HostError::InvalidArgument(
            "a WebSocket string span was null".into(),
        ));
    } else {
        std::slice::from_raw_parts(data, len)
    };
    std::str::from_utf8(bytes)
        .map_err(|_| HostError::InvalidArgument("a WebSocket string was not UTF-8".into()))
}

unsafe fn websocket_error(out: *mut *mut std::ffi::c_char, error: HostError) -> i32 {
    if !out.is_null() {
        let message = error.to_string().replace('\0', "�");
        *out = std::ffi::CString::new(message)
            .expect("NUL was replaced")
            .into_raw();
    }
    1
}

/// Whether this build linked an application WebSocket transport.
#[no_mangle]
pub extern "C" fn ibex2_websocket_supported() -> i32 {
    i32::from(cfg!(feature = "websocket"))
}

/// Start one JavaScript WebSocket source for an existing callback identity.
/// Protocols are newline-delimited validated HTTP tokens; a token cannot
/// itself contain a newline.
///
/// # Safety
/// `state` is a live runtime-state pointer and every input/out span is valid.
#[no_mangle]
pub unsafe extern "C" fn ibex2_websocket_open(
    state: *const RuntimeState,
    grants: *const crate::grant::GrantSet,
    subscription: u64,
    url: *const u8,
    url_len: usize,
    protocols: *const u8,
    protocols_len: usize,
    max_message: usize,
    out_error: *mut *mut std::ffi::c_char,
) -> u64 {
    if !out_error.is_null() {
        *out_error = std::ptr::null_mut();
    }
    let Some(state) = clone_queue(state) else {
        websocket_error(
            out_error,
            HostError::Failed("the runtime is detached".into()),
        );
        return 0;
    };
    let Some(grants) = crate::boundary_abi::clone_grants(grants) else {
        websocket_error(
            out_error,
            HostError::Failed("the WebSocket authority is detached".into()),
        );
        return 0;
    };
    let url = match websocket_input(url, url_len) {
        Ok(value) => value.to_string(),
        Err(error) => {
            websocket_error(out_error, error);
            return 0;
        }
    };
    let protocols = match websocket_input(protocols, protocols_len) {
        Ok("") => Vec::new(),
        Ok(value) => value.split('\n').map(str::to_string).collect(),
        Err(error) => {
            websocket_error(out_error, error);
            return 0;
        }
    };
    match state.open_websocket(subscription, grants, url, protocols, max_message) {
        Ok(handle) => handle,
        Err(error) => {
            websocket_error(out_error, error);
            0
        }
    }
}

/// Make a GC owner for a JavaScript WebSocket object.
///
/// # Safety
/// `state` is a live runtime-state pointer and `handle` came from open.
#[no_mangle]
pub unsafe extern "C" fn ibex2_websocket_owner_create(
    state: *const RuntimeState,
    handle: u64,
) -> *mut std::ffi::c_void {
    let Some(state) = clone_queue(state) else {
        return std::ptr::null_mut();
    };
    Box::into_raw(Box::new(WebSocketOwner {
        state: Arc::downgrade(&state),
        handle,
    }))
    .cast()
}

/// Release a WebSocket object's native connection after it is unreachable.
///
/// # Safety
/// `owner` is null or an unfreed pointer returned by owner_create.
#[no_mangle]
pub unsafe extern "C" fn ibex2_websocket_owner_destroy(owner: *mut std::ffi::c_void) {
    if owner.is_null() {
        return;
    }
    let owner = Box::from_raw(owner.cast::<WebSocketOwner>());
    if let Some(state) = owner.state.upgrade() {
        state.drop_websocket(owner.handle);
    }
}

/// Queue one text or binary message.
///
/// # Safety
/// `state` and `data` describe live spans for this call; `out_error` is writable.
#[no_mangle]
pub unsafe extern "C" fn ibex2_websocket_send(
    state: *const RuntimeState,
    handle: u64,
    binary: i32,
    data: *const u8,
    len: usize,
    out_error: *mut *mut std::ffi::c_char,
) -> i32 {
    if !out_error.is_null() {
        *out_error = std::ptr::null_mut();
    }
    let Some(state) = clone_queue(state) else {
        return websocket_error(
            out_error,
            HostError::Failed("the runtime is detached".into()),
        );
    };
    let bytes = if len == 0 {
        &[]
    } else if data.is_null() {
        return websocket_error(
            out_error,
            HostError::InvalidArgument("a WebSocket byte span was null".into()),
        );
    } else {
        std::slice::from_raw_parts(data, len)
    };
    let result = if binary != 0 {
        state.with_websocket(handle, |socket| socket.send_binary(bytes))
    } else {
        match std::str::from_utf8(bytes) {
            Ok(text) => state.with_websocket(handle, |socket| socket.send_text(text)),
            Err(_) => Err(HostError::InvalidArgument(
                "a WebSocket text message was not UTF-8".into(),
            )),
        }
    };
    match result {
        Ok(()) => 0,
        Err(error) => websocket_error(out_error, error),
    }
}

/// Begin the closing handshake. Code zero means the optional code was absent.
///
/// # Safety
/// Input spans are valid for this call and `out_error` is writable.
#[no_mangle]
pub unsafe extern "C" fn ibex2_websocket_close(
    state: *const RuntimeState,
    handle: u64,
    code: i32,
    reason: *const u8,
    reason_len: usize,
    out_error: *mut *mut std::ffi::c_char,
) -> i32 {
    if !out_error.is_null() {
        *out_error = std::ptr::null_mut();
    }
    let Some(state) = clone_queue(state) else {
        return websocket_error(
            out_error,
            HostError::Failed("the runtime is detached".into()),
        );
    };
    let reason = match websocket_input(reason, reason_len) {
        Ok(value) => value,
        Err(error) => return websocket_error(out_error, error),
    };
    let code = (code != 0).then_some(code as u16);
    match state.with_websocket(handle, |socket| socket.close(code, reason)) {
        Ok(()) => 0,
        Err(error) => websocket_error(out_error, error),
    }
}

/// Read `readyState`; an already-collected handle is CLOSED.
///
/// # Safety
/// `state` must remain a live runtime-state pointer for this call.
#[no_mangle]
pub unsafe extern "C" fn ibex2_websocket_ready_state(
    state: *const RuntimeState,
    handle: u64,
) -> i32 {
    let Some(state) = clone_queue(state) else {
        return 3;
    };
    state
        .with_websocket(handle, |socket| Ok(socket.ready_state() as i32))
        .unwrap_or(3)
}

/// Read the transport queue plus bytes discarded after closing.
///
/// # Safety
/// `state` must remain a live runtime-state pointer for this call.
#[no_mangle]
pub unsafe extern "C" fn ibex2_websocket_buffered_amount(
    state: *const RuntimeState,
    handle: u64,
) -> usize {
    let Some(state) = clone_queue(state) else {
        return 0;
    };
    state
        .with_websocket(handle, |socket| Ok(socket.buffered_amount()))
        .unwrap_or(0)
}

/// Test-source seam used by the engine fixtures; production event sources call
/// `RuntimeState::publish_event` from their Rust binding.
///
/// # Safety
/// `state` must remain a live runtime-state pointer for this call.
#[cfg(feature = "bindings")]
#[no_mangle]
pub unsafe extern "C" fn ibex2_test_publish_event(
    state: *const RuntimeState,
    subscription: u64,
) -> std::ffi::c_int {
    let Some(state) = clone_queue(state) else {
        return 0;
    };
    std::ffi::c_int::from(state.publish_event(subscription, HostValue::Undefined))
}

struct ResponseOwner {
    state: std::sync::Weak<RuntimeState>,
    handle: u64,
}

/// Make a GC owner that does not keep the runtime alive.
/// # Safety
/// `queue` must be a live pointer returned by `ibex2_queue_create`.
#[no_mangle]
pub unsafe extern "C" fn ibex2_response_owner_create(
    queue: *const RuntimeState,
    handle: f64,
) -> *mut std::ffi::c_void {
    let Some(state) = clone_queue(queue) else {
        return std::ptr::null_mut();
    };
    if handle.fract() != 0.0 || !(1.0..=9_007_199_254_740_991.0).contains(&handle) {
        return std::ptr::null_mut();
    }
    Box::into_raw(Box::new(ResponseOwner {
        state: Arc::downgrade(&state),
        handle: handle as u64,
    }))
    .cast()
}

/// Release a collected JS body's outstanding native request.
/// # Safety
/// `owner` must be null or an unfreed pointer returned by `ibex2_response_owner_create`.
#[no_mangle]
pub unsafe extern "C" fn ibex2_response_owner_destroy(owner: *mut std::ffi::c_void) {
    if owner.is_null() {
        return;
    }
    let owner = Box::from_raw(owner.cast::<ResponseOwner>());
    if let Some(state) = owner.state.upgrade() {
        state.cancel_response(owner.handle);
    }
}

struct HeadersOwner {
    state: std::sync::Weak<RuntimeState>,
    handle: u64,
}

/// Attach one Rust header-list handle to one engine-owned `Headers` object.
/// The weak state makes collection after adapter detach or runtime teardown a
/// no-op instead of retaining or dereferencing the runtime.
/// # Safety
/// `queue` must be a live pointer returned by `ibex2_queue_create`.
#[no_mangle]
pub unsafe extern "C" fn ibex2_headers_owner_create(
    queue: *const RuntimeState,
    handle: f64,
) -> *mut std::ffi::c_void {
    let Some(state) = clone_queue(queue) else {
        return std::ptr::null_mut();
    };
    if handle.fract() != 0.0 || !(1.0..=9_007_199_254_740_991.0).contains(&handle) {
        return std::ptr::null_mut();
    }
    let handle = handle as u64;
    if state.with_headers(handle, |_| ()).is_none() {
        return std::ptr::null_mut();
    }
    Box::into_raw(Box::new(HeadersOwner {
        state: Arc::downgrade(&state),
        handle,
    }))
    .cast()
}

/// Release a header list when its JavaScript `Headers` object is collected.
/// An explicit op 51 release removes the same row first, making this idempotent.
/// # Safety
/// `owner` must be null or an unfreed pointer from `ibex2_headers_owner_create`.
#[no_mangle]
pub unsafe extern "C" fn ibex2_headers_owner_destroy(owner: *mut std::ffi::c_void) {
    if owner.is_null() {
        return;
    }
    let owner = Box::from_raw(owner.cast::<HeadersOwner>());
    if let Some(state) = owner.state.upgrade() {
        state.drop_headers(owner.handle);
    }
}

struct CryptoKeyOwner {
    state: std::sync::Weak<RuntimeState>,
    handle: u64,
}

/// Attach one Rust key handle to one engine-owned `CryptoKey` object.
/// # Safety
/// `queue` must be a live pointer returned by `ibex2_queue_create`.
#[no_mangle]
pub unsafe extern "C" fn ibex2_crypto_key_owner_create(
    queue: *const RuntimeState,
    handle: f64,
) -> *mut std::ffi::c_void {
    let Some(state) = clone_queue(queue) else {
        return std::ptr::null_mut();
    };
    if handle.fract() != 0.0 || !(1.0..=9_007_199_254_740_991.0).contains(&handle) {
        return std::ptr::null_mut();
    }
    let handle = handle as u64;
    if state.with_crypto_key(handle, |_| ()).is_none() {
        return std::ptr::null_mut();
    }
    Box::into_raw(Box::new(CryptoKeyOwner {
        state: Arc::downgrade(&state),
        handle,
    }))
    .cast()
}

/// Release a key when its JavaScript `CryptoKey` is collected.
/// # Safety
/// `owner` must be null or an unfreed pointer from `ibex2_crypto_key_owner_create`.
#[no_mangle]
pub unsafe extern "C" fn ibex2_crypto_key_owner_destroy(owner: *mut std::ffi::c_void) {
    if owner.is_null() {
        return;
    }
    let owner = Box::from_raw(owner.cast::<CryptoKeyOwner>());
    if let Some(state) = owner.state.upgrade() {
        state.release_crypto_key(owner.handle);
    }
}

/// Test and diagnostics witness for the per-runtime key registry.
/// # Safety
/// `queue` must be null or a live pointer returned by `ibex2_queue_create`.
#[no_mangle]
pub unsafe extern "C" fn ibex2_crypto_key_count(queue: *const RuntimeState) -> usize {
    borrow_state(queue).map_or(0, RuntimeState::crypto_key_count)
}

/// Borrow the runtime state without taking ownership.
///
/// # Safety
/// `state` must be a live pointer from `ibex2_queue_create`.
pub unsafe fn borrow_state<'a>(state: *const RuntimeState) -> Option<&'a RuntimeState> {
    if state.is_null() {
        None
    } else {
        Some(&*state)
    }
}

/// Borrow a queue pointer as an `Arc` without consuming the caller's reference.
///
/// # Safety
/// `queue` must be a live pointer from `ibex2_queue_create`.
pub(crate) unsafe fn clone_queue(queue: *const RuntimeState) -> Option<Arc<RuntimeState>> {
    if queue.is_null() {
        return None;
    }
    Arc::increment_strong_count(queue);
    Some(Arc::from_raw(queue))
}
