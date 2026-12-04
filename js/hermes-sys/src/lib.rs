//! Narrow native FFI bindings to Exact's patched Thin Hermes static archive
//! (`libhermesvmlean_a` + `libjsi` + `libboost_context`; LLP 1198 D5).
//!
//! Built with `HERMESVM_EXCEPTION_ON_OOM=ON`, `HERMES_ENABLE_INTL=OFF`, and the
//! cumulative external-memory cap patch (`patches/external-memory-cap.patch`) so
//! both JS heap objects and external/carrier `ArrayBuffer` backing stores enforce
//! `MaxHeapSize` unforgeably without a growing Hermes fork.

use std::ffi::{c_char, c_void};

/// Resolved host `hermesc` bytecode compiler paired with the linked Thin Hermes archive.
pub const HERMESC_PATH: &str = env!("EXACT_HERMES_HERMESC_PATH");

/// Selected Thin Hermes build profile (`os-nointl` by default, or `o3-nointl`).
pub const ARCHIVE_PROFILE: &str = env!("EXACT_HERMES_PROFILE");

/// Status codes returned by the C++17 Thin Hermes bridge.
pub const EXACT_HERMES_OK: i32 = 0;
pub const EXACT_HERMES_OOM: i32 = 1;
pub const EXACT_HERMES_TIMEOUT: i32 = 2;
pub const EXACT_HERMES_JS_ERROR: i32 = 3;
pub const EXACT_HERMES_UNSETTLED_PROMISE: i32 = 4;
pub const EXACT_HERMES_UNKNOWN_EXPORT: i32 = 5;
pub const EXACT_HERMES_UNKNOWN_POST_EXPORT: i32 = 7;
pub const EXACT_HERMES_INTERNAL_ERROR: i32 = 6;
pub const EXACT_HERMES_BAD_REPLY: i32 = 8;

/// Direct binary wire tags shared across the Rust <-> C++ JSI boundary.
pub const EXACT_WIRE_UNIT: u8 = 0;
pub const EXACT_WIRE_BOOL: u8 = 1;
pub const EXACT_WIRE_F64: u8 = 2;
pub const EXACT_WIRE_STR: u8 = 3;
pub const EXACT_WIRE_ARRAY: u8 = 4;
pub const EXACT_WIRE_OBJECT: u8 = 5;
pub const EXACT_WIRE_RECORD: u8 = 6;
pub const EXACT_WIRE_OPTION: u8 = 7;

#[cfg(all(debug_assertions, feature = "wire-test"))]
#[repr(C)]
#[derive(Default)]
pub struct ExactWireWork {
    pub names: usize,
    pub identifiers: usize,
    pub reads: usize,
    pub writes: usize,
    pub schema_rows: usize,
    pub intrinsics: usize,
    pub diagnostic_records: usize,
    pub diagnostic_scans: usize,
    pub diagnostic_keys: usize,
    pub seed: u8,
}

#[repr(C)]
pub struct ExactHermesRt {
    _private: [u8; 0],
}

#[repr(C)]
#[derive(Default)]
pub struct ExactBytesOut {
    pub ptr: *mut u8,
    pub len: usize,
    pub cap: usize,
}

impl ExactBytesOut {
    pub fn as_slice(&self) -> &[u8] {
        if self.ptr.is_null() || self.len == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
        }
    }
}

impl Drop for ExactBytesOut {
    fn drop(&mut self) {
        unsafe { exact_hermes_bytes_free(self) };
    }
}

pub type ExactConsoleFn = unsafe extern "C" fn(
    ctx: *mut c_void,
    level: *const u8,
    level_len: usize,
    msg: *const u8,
    msg_len: usize,
);

pub type ExactRandomBytesFn = unsafe extern "C" fn(
    ctx: *mut c_void,
    out_buf: *mut u8,
    len: usize,
    err_buf: *mut c_char,
    err_cap: usize,
) -> i32;

pub type ExactRandomUuidFn = unsafe extern "C" fn(
    ctx: *mut c_void,
    out_uuid: *mut u8,
    out_cap: usize,
    err_buf: *mut c_char,
    err_cap: usize,
) -> i32;

pub type ExactShaDigestFn = unsafe extern "C" fn(
    ctx: *mut c_void,
    alg: *const u8,
    alg_len: usize,
    data: *const u8,
    data_len: usize,
    out_buf: *mut u8,
    out_cap: usize,
    err_buf: *mut c_char,
    err_cap: usize,
) -> i32;

pub type ExactUrlParseFn = unsafe extern "C" fn(
    ctx: *mut c_void,
    input: *const u8,
    input_len: usize,
    base: *const u8,
    base_len: usize,
    has_base: bool,
    out_parts: *mut ExactBytesOut,
    err_buf: *mut c_char,
    err_cap: usize,
) -> i32;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ExactHostCallbacks {
    pub ctx: *mut c_void,
    pub console_fn: Option<ExactConsoleFn>,
    pub diagnostic_fn: Option<ExactConsoleFn>,
    pub random_bytes_fn: Option<ExactRandomBytesFn>,
    pub random_uuid_fn: Option<ExactRandomUuidFn>,
    pub sha_digest_fn: Option<ExactShaDigestFn>,
    pub url_parse_fn: Option<ExactUrlParseFn>,
}

unsafe extern "C" {
    pub fn exact_hermes_create(
        max_heap_bytes: usize,
        disable_eval: bool,
        enable_detach: bool,
        callbacks: ExactHostCallbacks,
        shapes: *const u8,
        shapes_len: usize,
        err_buf: *mut c_char,
        err_cap: usize,
    ) -> *mut ExactHermesRt;

    #[cfg(all(debug_assertions, feature = "wire-test"))]
    pub fn exact_hermes_test_wire(rt: *mut ExactHermesRt, work: *mut ExactWireWork);

    pub fn exact_hermes_destroy(rt: *mut ExactHermesRt) -> bool;

    pub fn exact_hermes_bytecode_sanity_check(hbc: *const u8, len: usize) -> bool;

    pub fn exact_hermes_trigger_timeout(rt: *mut ExactHermesRt);

    pub fn exact_hermes_eval_hbc(
        rt: *mut ExactHermesRt,
        hbc: *const u8,
        hbc_len: usize,
        source_url: *const c_char,
        err_buf: *mut c_char,
        err_cap: usize,
    ) -> i32;

    pub fn exact_hermes_run_prelude(
        rt: *mut ExactHermesRt,
        prelude_hbc: *const u8,
        prelude_len: usize,
        freeze_intrinsics: bool,
        err_buf: *mut c_char,
        err_cap: usize,
    ) -> i32;

    pub fn exact_hermes_call_export(
        rt: *mut ExactHermesRt,
        export_name: *const u8,
        export_name_len: usize,
        args_wire: *const u8,
        args_wire_len: usize,
        reply_tags: *const u8,
        out_value: *mut ExactBytesOut,
        err_buf: *mut c_char,
        err_cap: usize,
    ) -> i32;

    pub fn exact_hermes_call_with_detached_buffer(
        rt: *mut ExactHermesRt,
        export_name: *const u8,
        export_name_len: usize,
        post_export: *const u8,
        post_export_len: usize,
        payload: *const u8,
        payload_len: usize,
        out_value: *mut ExactBytesOut,
        err_buf: *mut c_char,
        err_cap: usize,
    ) -> i32;

    pub fn exact_hermes_push_carrier_buffers(
        rt: *mut ExactHermesRt,
        count: usize,
        chunk_bytes: usize,
        err_buf: *mut c_char,
        err_cap: usize,
    ) -> i32;

    pub fn exact_hermes_bytes_alloc(out: *mut ExactBytesOut, len: usize) -> *mut u8;
    pub fn exact_hermes_bytes_free(out: *mut ExactBytesOut);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn callbacks() -> ExactHostCallbacks {
        ExactHostCallbacks {
            ctx: std::ptr::null_mut(),
            console_fn: None,
            diagnostic_fn: None,
            random_bytes_fn: None,
            random_uuid_fn: None,
            sha_digest_fn: None,
            url_parse_fn: None,
        }
    }

    fn runtime(shapes: &[u8], err: &mut [c_char]) -> *mut ExactHermesRt {
        unsafe {
            exact_hermes_create(
                16 * 1024 * 1024,
                false,
                false,
                callbacks(),
                shapes.as_ptr(),
                shapes.len(),
                err.as_mut_ptr(),
                err.len(),
            )
        }
    }

    #[test]
    fn native_registration_refuses_duplicate_slots() {
        let mut shapes = 2u32.to_le_bytes().to_vec();
        shapes.extend([EXACT_WIRE_F64, EXACT_WIRE_RECORD]);
        shapes.extend(2u32.to_le_bytes());
        for _ in 0..2 {
            shapes.extend(1u32.to_le_bytes());
            shapes.push(b'n');
            shapes.extend(0u32.to_le_bytes());
        }
        shapes.extend(0u32.to_le_bytes()); // argument count
        shapes.extend(1u32.to_le_bytes()); // reply root
        let mut error = [0; 256];
        let rt = runtime(&shapes, &mut error);
        assert!(rt.is_null(), "duplicate native slots were registered");
        assert_eq!(
            unsafe { std::ffi::CStr::from_ptr(error.as_ptr()) }
                .to_str()
                .unwrap(),
            "duplicate record field n"
        );
    }

    #[test]
    fn seeded_hermesc_and_runtime_create_destroy_work() {
        assert!(
            std::path::Path::new(HERMESC_PATH).is_file(),
            "hermesc binary must exist"
        );
        let callbacks = ExactHostCallbacks {
            ctx: std::ptr::null_mut(),
            console_fn: None,
            diagnostic_fn: None,
            random_bytes_fn: None,
            random_uuid_fn: None,
            sha_digest_fn: None,
            url_parse_fn: None,
        };
        let mut err = [0 as c_char; 256];
        let rt = unsafe {
            exact_hermes_create(
                16 * 1024 * 1024,
                true,
                false,
                callbacks,
                std::ptr::null(),
                0,
                err.as_mut_ptr(),
                err.len(),
            )
        };
        assert!(!rt.is_null(), "Thin Hermes runtime creation failed");
        assert!(unsafe { exact_hermes_destroy(rt) });
    }
}
