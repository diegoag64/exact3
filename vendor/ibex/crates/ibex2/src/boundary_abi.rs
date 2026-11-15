//! The C ABI carrying `hostCall(op, args)` across the engine seam.
//!
//! LLP 0059.000 §1 asks for **one** surface, so this is one entry point taking
//! an opcode and an argument vector — not N specific entry points, which would
//! be a different design wearing the same words.
//!
//! §1.1: primitives and handles only. A value is a tag plus either a double or
//! a pointer/length pair; strings and byte buffers cross as borrowed spans in
//! and Rust-owned allocations out. Nothing is serialized.
//!
//! @ref LLP 0059.000 — one surface, no JSON

use std::ffi::{c_char, c_int, c_uchar};

use crate::boundary::{HostArg, HostError, HostValue};
use crate::grant::GrantSet;
use crate::host_opcodes;
use crate::stdlib::{base64, console, crypto, text, url};

#[path = "bindings/headers_ops.rs"]
mod headers_ops;

pub const TAG_UNDEFINED: i32 = 0;
pub const TAG_NULL: i32 = 1;
pub const TAG_BOOL: i32 = 2;
pub const TAG_NUMBER: i32 = 3;
pub const TAG_STRING: i32 = 4;
pub const TAG_BYTES: i32 = 5;

/// One value on the boundary. Repr-C so the shim and Rust agree byte for byte.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct AbiValue {
    pub tag: i32,
    pub number: f64,
    pub data: *const c_uchar,
    pub len: usize,
}

impl AbiValue {
    fn undefined() -> Self {
        Self {
            tag: TAG_UNDEFINED,
            number: 0.0,
            data: std::ptr::null(),
            len: 0,
        }
    }

    /// Borrow this value as an argument. **No bytes are copied** — see
    /// LLP 0059.000 §1.2. `HostArg` has no owned byte variant, so this cannot
    /// silently regress into a copy.
    ///
    /// # Safety
    /// `data`/`len` must describe a span valid for the duration of the call,
    /// and the returned borrow must not outlive it.
    unsafe fn borrow<'a>(self) -> Result<HostArg<'a>, HostError> {
        Ok(match self.tag {
            TAG_UNDEFINED => HostArg::Undefined,
            TAG_NULL => HostArg::Null,
            TAG_BOOL => HostArg::Bool(self.number != 0.0),
            TAG_NUMBER => HostArg::Number(self.number),
            TAG_STRING => {
                // The engine already produced UTF-8; borrow it rather than
                // re-validating into a new String. Invalid UTF-8 here would be
                // an engine bug, so it is an error rather than a lossy repair.
                let text = std::str::from_utf8(self.span()).map_err(|_| {
                    HostError::InvalidArgument("string argument was not valid UTF-8".into())
                })?;
                HostArg::Str(text)
            }
            TAG_BYTES => HostArg::Bytes(self.span()),
            other => {
                return Err(HostError::InvalidArgument(format!(
                    "unknown value tag {other}"
                )))
            }
        })
    }

    /// Borrow a byte argument mutably, so Rust writes through to the engine's
    /// own buffer.
    ///
    /// This is the inbound half of §1.2 and the reason `ArrayBuffer` is in the
    /// boundary contract at all: `encodeInto` must be visible in the buffer the
    /// caller already holds, and an `encodeInto` that copies has implemented
    /// `encode` with extra steps.
    ///
    /// # Safety
    /// The span must be valid, writable, and unaliased for the call.
    unsafe fn borrow_mut<'a>(self) -> Option<&'a mut [u8]> {
        if self.tag != TAG_BYTES || self.data.is_null() || self.len == 0 {
            return None;
        }
        Some(std::slice::from_raw_parts_mut(
            self.data as *mut u8,
            self.len,
        ))
    }

    unsafe fn span<'a>(self) -> &'a [u8] {
        if self.data.is_null() || self.len == 0 {
            return &[];
        }
        std::slice::from_raw_parts(self.data, self.len)
    }
}

/// Ops the pure tier answers. Delegating and ambient ops arrive with the
/// job-queue adapter; they are not squeezed into this synchronous path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum Op {
    ConsoleLog = host_opcodes::inline::CONSOLE_LOG,
    ConsoleInfo = host_opcodes::inline::CONSOLE_INFO,
    ConsoleDebug = host_opcodes::inline::CONSOLE_DEBUG,
    ConsoleWarn = host_opcodes::inline::CONSOLE_WARN,
    ConsoleError = host_opcodes::inline::CONSOLE_ERROR,
    Btoa = host_opcodes::inline::BTOA,
    Atob = host_opcodes::inline::ATOB,
    TextEncode = host_opcodes::inline::TEXT_ENCODE,
    TextDecode = host_opcodes::inline::TEXT_DECODE,
    TextEncodeInto = host_opcodes::inline::TEXT_ENCODE_INTO,
    UrlParse = host_opcodes::inline::URL_PARSE,
    UrlSearchParamsGet = host_opcodes::inline::URL_SEARCH_PARAMS_GET,
    UrlSet = host_opcodes::inline::URL_SET,
    UrlSearchParamsGetAll = host_opcodes::inline::URL_SEARCH_PARAMS_GET_ALL,
    UrlSearchParamsHas = host_opcodes::inline::URL_SEARCH_PARAMS_HAS,
    UrlSearchParamsSet = host_opcodes::inline::URL_SEARCH_PARAMS_SET,
    UrlSearchParamsAppend = host_opcodes::inline::URL_SEARCH_PARAMS_APPEND,
    UrlSearchParamsDelete = host_opcodes::inline::URL_SEARCH_PARAMS_DELETE,
    UrlSearchParamsSort = host_opcodes::inline::URL_SEARCH_PARAMS_SORT,
    UrlSearchParamsEntries = host_opcodes::inline::URL_SEARCH_PARAMS_ENTRIES,
    UrlSearchParamsNormalize = host_opcodes::inline::URL_SEARCH_PARAMS_NORMALIZE,
    HeadersNew = host_opcodes::inline::HEADERS_NEW,
    HeadersAppend = host_opcodes::inline::HEADERS_APPEND,
    HeadersSet = host_opcodes::inline::HEADERS_SET,
    HeadersGet = host_opcodes::inline::HEADERS_GET,
    HeadersHas = host_opcodes::inline::HEADERS_HAS,
    HeadersDelete = host_opcodes::inline::HEADERS_DELETE,
    HeadersCount = host_opcodes::inline::HEADERS_COUNT,
    HeadersNameAt = host_opcodes::inline::HEADERS_NAME_AT,
    HeadersValueAt = host_opcodes::inline::HEADERS_VALUE_AT,
    HeadersValidName = host_opcodes::inline::HEADERS_VALID_NAME,
    HeadersValidValue = host_opcodes::inline::HEADERS_VALID_VALUE,
    HeadersFree = host_opcodes::inline::HEADERS_FREE,
    TimerSet = host_opcodes::inline::TIMER_SET,
    TimerSetRepeating = host_opcodes::inline::TIMER_SET_REPEATING,
    TimerClear = host_opcodes::inline::TIMER_CLEAR,
    PerformanceNow = host_opcodes::inline::PERFORMANCE_NOW,
    CryptoRandomUuid = host_opcodes::inline::CRYPTO_RANDOM_UUID,
    CryptoGetRandomValues = host_opcodes::inline::CRYPTO_GET_RANDOM_VALUES,
    FetchControl = host_opcodes::inline::FETCH_CONTROL,
    MultipartBoundary = host_opcodes::inline::MULTIPART_BOUNDARY,
    MultipartEncode = host_opcodes::inline::MULTIPART_ENCODE,
    SqliteResult = host_opcodes::inline::SQLITE_RESULT,
    SubtleDigest = host_opcodes::subtle::DIGEST,
    SubtleImportKey = host_opcodes::subtle::IMPORT_KEY,
    SubtleExportKey = host_opcodes::subtle::EXPORT_KEY,
    SubtleGenerateKey = host_opcodes::subtle::GENERATE_KEY,
    SubtleSign = host_opcodes::subtle::SIGN,
    SubtleVerify = host_opcodes::subtle::VERIFY,
    SubtleEncrypt = host_opcodes::subtle::ENCRYPT,
    SubtleDecrypt = host_opcodes::subtle::DECRYPT,
    SubtleDeriveBits = host_opcodes::subtle::DERIVE_BITS,
    SubtleDeriveKey = host_opcodes::subtle::DERIVE_KEY,
}

impl Op {
    fn from_u32(value: u32) -> Option<Self> {
        Some(match value {
            host_opcodes::inline::CONSOLE_LOG => Op::ConsoleLog,
            host_opcodes::inline::CONSOLE_INFO => Op::ConsoleInfo,
            host_opcodes::inline::CONSOLE_DEBUG => Op::ConsoleDebug,
            host_opcodes::inline::CONSOLE_WARN => Op::ConsoleWarn,
            host_opcodes::inline::CONSOLE_ERROR => Op::ConsoleError,
            host_opcodes::inline::BTOA => Op::Btoa,
            host_opcodes::inline::ATOB => Op::Atob,
            host_opcodes::inline::TEXT_ENCODE => Op::TextEncode,
            host_opcodes::inline::TEXT_DECODE => Op::TextDecode,
            host_opcodes::inline::TEXT_ENCODE_INTO => Op::TextEncodeInto,
            host_opcodes::inline::URL_SEARCH_PARAMS_NORMALIZE => Op::UrlSearchParamsNormalize,
            host_opcodes::inline::URL_PARSE => Op::UrlParse,
            host_opcodes::inline::URL_SEARCH_PARAMS_GET => Op::UrlSearchParamsGet,
            host_opcodes::inline::URL_SET => Op::UrlSet,
            host_opcodes::inline::URL_SEARCH_PARAMS_GET_ALL => Op::UrlSearchParamsGetAll,
            host_opcodes::inline::URL_SEARCH_PARAMS_HAS => Op::UrlSearchParamsHas,
            host_opcodes::inline::URL_SEARCH_PARAMS_SET => Op::UrlSearchParamsSet,
            host_opcodes::inline::URL_SEARCH_PARAMS_APPEND => Op::UrlSearchParamsAppend,
            host_opcodes::inline::URL_SEARCH_PARAMS_DELETE => Op::UrlSearchParamsDelete,
            host_opcodes::inline::URL_SEARCH_PARAMS_SORT => Op::UrlSearchParamsSort,
            host_opcodes::inline::URL_SEARCH_PARAMS_ENTRIES => Op::UrlSearchParamsEntries,
            host_opcodes::inline::HEADERS_NEW => Op::HeadersNew,
            host_opcodes::inline::HEADERS_APPEND => Op::HeadersAppend,
            host_opcodes::inline::HEADERS_SET => Op::HeadersSet,
            host_opcodes::inline::HEADERS_GET => Op::HeadersGet,
            host_opcodes::inline::HEADERS_HAS => Op::HeadersHas,
            host_opcodes::inline::HEADERS_DELETE => Op::HeadersDelete,
            host_opcodes::inline::HEADERS_COUNT => Op::HeadersCount,
            host_opcodes::inline::HEADERS_NAME_AT => Op::HeadersNameAt,
            host_opcodes::inline::HEADERS_VALUE_AT => Op::HeadersValueAt,
            host_opcodes::inline::HEADERS_VALID_NAME => Op::HeadersValidName,
            host_opcodes::inline::HEADERS_VALID_VALUE => Op::HeadersValidValue,
            host_opcodes::inline::HEADERS_FREE => Op::HeadersFree,
            host_opcodes::inline::TIMER_SET => Op::TimerSet,
            host_opcodes::inline::TIMER_SET_REPEATING => Op::TimerSetRepeating,
            host_opcodes::inline::TIMER_CLEAR => Op::TimerClear,
            host_opcodes::inline::PERFORMANCE_NOW => Op::PerformanceNow,
            host_opcodes::inline::CRYPTO_RANDOM_UUID => Op::CryptoRandomUuid,
            host_opcodes::inline::CRYPTO_GET_RANDOM_VALUES => Op::CryptoGetRandomValues,
            host_opcodes::inline::FETCH_CONTROL => Op::FetchControl,
            host_opcodes::inline::MULTIPART_BOUNDARY => Op::MultipartBoundary,
            host_opcodes::inline::MULTIPART_ENCODE => Op::MultipartEncode,
            host_opcodes::inline::SQLITE_RESULT => Op::SqliteResult,
            host_opcodes::subtle::DIGEST => Op::SubtleDigest,
            host_opcodes::subtle::IMPORT_KEY => Op::SubtleImportKey,
            host_opcodes::subtle::EXPORT_KEY => Op::SubtleExportKey,
            host_opcodes::subtle::GENERATE_KEY => Op::SubtleGenerateKey,
            host_opcodes::subtle::SIGN => Op::SubtleSign,
            host_opcodes::subtle::VERIFY => Op::SubtleVerify,
            host_opcodes::subtle::ENCRYPT => Op::SubtleEncrypt,
            host_opcodes::subtle::DECRYPT => Op::SubtleDecrypt,
            host_opcodes::subtle::DERIVE_BITS => Op::SubtleDeriveBits,
            host_opcodes::subtle::DERIVE_KEY => Op::SubtleDeriveKey,
            _ => return None,
        })
    }

    fn console_level(self) -> Option<console::Level> {
        Some(match self {
            Op::ConsoleLog => console::Level::Log,
            Op::ConsoleInfo => console::Level::Info,
            Op::ConsoleDebug => console::Level::Debug,
            Op::ConsoleWarn => console::Level::Warn,
            Op::ConsoleError => console::Level::Error,
            _ => return None,
        })
    }
}

thread_local! {
    /// The console queue for this runtime's thread.
    ///
    /// Thread-local rather than global: a runtime belongs to one thread, and a
    /// process-wide queue would interleave two runtimes' output. Note this is
    /// buffering, NOT authority — LLP 0060 D1 forbids ambient authority, and
    /// nothing capability-bearing may ever live here.
    static CONSOLE: std::cell::RefCell<console::Console> =
        std::cell::RefCell::new(console::Console::with_capacity(4096));
}

/// Drain this thread's console queue.
pub fn drain_console() -> Vec<console::Record> {
    CONSOLE.with(|c| c.borrow_mut().drain())
}

/// Report an error that escaped a host task's callback — a timer's, a
/// settlement's — as a console error. The pump catches so one throwing
/// callback does not stop the tasks behind it; before this it also said
/// nothing, and an application whose timer threw saw the timer stop and
/// nothing else.
///
/// # Safety
/// `message` must be a valid NUL-terminated string or null.
#[no_mangle]
pub unsafe extern "C" fn ibex2_report_uncaught(message: *const c_char) {
    let text = if message.is_null() {
        "uncaught error".to_string()
    } else {
        std::ffi::CStr::from_ptr(message)
            .to_string_lossy()
            .into_owned()
    };
    let line = format!("Uncaught {text}");
    CONSOLE.with(|c| {
        c.borrow_mut()
            .write(console::Level::Error, &[HostArg::Str(&line)])
    });
}

fn dispatch(
    op: Op,
    args: &[HostArg],
    state: Option<&crate::task::RuntimeState>,
) -> Result<HostValue, HostError> {
    if let Some(result) = crate::stdlib::subtle_abi::dispatch(op as u32, args, state) {
        return result;
    }
    if let Some(result) = headers_ops::dispatch(op as u32, args, state) {
        return result;
    }
    if let Some(level) = op.console_level() {
        CONSOLE.with(|c| c.borrow_mut().write(level, args));
        return Ok(HostValue::Undefined);
    }

    let first_str = |label: &str| -> Result<&str, HostError> {
        args.first()
            .and_then(HostArg::as_str)
            .ok_or_else(|| HostError::InvalidArgument(format!("{label} expects a string")))
    };
    fn str_at<'a>(args: &'a [HostArg<'a>], index: usize, what: &str) -> Result<&'a str, HostError> {
        args.get(index)
            .and_then(HostArg::as_str)
            .ok_or_else(|| HostError::InvalidArgument(format!("expected {what}")))
    }

    if matches!(
        op,
        Op::TimerSet | Op::TimerSetRepeating | Op::TimerClear | Op::PerformanceNow
    ) {
        let state = state.ok_or_else(|| HostError::Failed("no runtime state".into()))?;
        let number = |index: usize| -> f64 {
            match args.get(index) {
                Some(HostArg::Number(n)) => *n,
                _ => 0.0,
            }
        };
        return Ok(match op {
            Op::PerformanceNow => HostValue::Number(state.now()),
            Op::TimerClear => {
                state.clear_timer(number(0) as u64);
                HostValue::Undefined
            }
            _ => HostValue::Number(state.set_timer(number(0), op == Op::TimerSetRepeating) as f64),
        });
    }

    match op {
        Op::CryptoRandomUuid => crypto::random_uuid().map(HostValue::Str),
        Op::MultipartBoundary => crate::stdlib::multipart::generate_boundary()
            .map(HostValue::Str)
            .map_err(|error| HostError::Failed(format!("TypeError: {error}"))),
        Op::MultipartEncode => encode_multipart(args),
        Op::SqliteResult => crate::sqlite_abi::result_field(args, state),
        Op::FetchControl => {
            let state = state.ok_or_else(|| HostError::Failed("no runtime state".into()))?;
            match args.first() {
                Some(HostArg::Number(0.0)) => Ok(HostValue::Number(state.create_control() as f64)),
                Some(HostArg::Number(action)) if *action == 1.0 || *action == 2.0 => {
                    let handle = match args.get(1) {
                        Some(HostArg::Number(n)) => valid_handle(*n)?,
                        _ => {
                            return Err(HostError::InvalidArgument(
                                "fetch control handle expected".into(),
                            ))
                        }
                    };
                    if *action == 1.0 {
                        if let Some(control) = state.control(handle) {
                            control.abort();
                        }
                    } else {
                        state.release_control(handle);
                    }
                    Ok(HostValue::Undefined)
                }
                _ => Err(HostError::InvalidArgument(
                    "unknown fetch control operation".into(),
                )),
            }
        }
        Op::Btoa => base64::btoa(first_str("btoa")?).map(HostValue::Str),
        Op::Atob => base64::atob(first_str("atob")?).map(HostValue::Str),
        Op::TextEncode => Ok(HostValue::Bytes(text::encode(first_str("encode")?))),
        Op::TextDecode => {
            let bytes = args
                .first()
                .and_then(HostArg::as_bytes)
                .ok_or_else(|| HostError::InvalidArgument("decode expects bytes".into()))?;
            let fatal = matches!(args.get(1), Some(HostArg::Bool(true)));
            let ignore_bom = matches!(args.get(2), Some(HostArg::Bool(true)));
            let on_invalid = if fatal {
                text::OnInvalid::Throw
            } else {
                text::OnInvalid::Replace
            };
            text::decode(bytes, on_invalid, ignore_bom).map(HostValue::Str)
        }
        Op::UrlParse => {
            let base = args.get(1).and_then(HostArg::as_str);
            // Every component, one per line: the object shape is the binding
            // layer's job, and it should not have to ask eleven times.
            url::parse(first_str("URL")?, base).map(|parsed| HostValue::Str(parsed.joined()))
        }
        Op::UrlSet => {
            let field = str_at(args, 1, "a field name")?;
            let value = str_at(args, 2, "a value")?;
            url::set(first_str("URL")?, field, value).map(|parsed| HostValue::Str(parsed.joined()))
        }
        // URLSearchParams: the object's whole state is its query string, and
        // every method is one crossing that reads or rewrites it here, so the
        // list semantics — order, duplicates, form-urlencoded escaping — have
        // exactly one implementation.
        Op::UrlSearchParamsNormalize => Ok(HostValue::Str(
            url::SearchParams::parse(first_str("URLSearchParams")?).to_query_string(),
        )),
        Op::UrlSearchParamsGet => {
            let params = url::SearchParams::parse(first_str("URLSearchParams")?);
            Ok(match params.get(str_at(args, 1, "a name")?) {
                Some(value) => HostValue::Str(value.to_string()),
                None => HostValue::Null,
            })
        }
        Op::UrlSearchParamsGetAll => {
            let params = url::SearchParams::parse(first_str("URLSearchParams")?);
            Ok(HostValue::Str(
                params.get_all_json(str_at(args, 1, "a name")?),
            ))
        }
        Op::UrlSearchParamsHas => {
            let params = url::SearchParams::parse(first_str("URLSearchParams")?);
            let name = str_at(args, 1, "a name")?;
            Ok(HostValue::Bool(
                match args.get(2).and_then(HostArg::as_str) {
                    Some(value) => params.has_pair(name, value),
                    None => params.has(name),
                },
            ))
        }
        Op::UrlSearchParamsSet | Op::UrlSearchParamsAppend => {
            let mut params = url::SearchParams::parse(first_str("URLSearchParams")?);
            let name = str_at(args, 1, "a name")?;
            let value = str_at(args, 2, "a value")?;
            if op == Op::UrlSearchParamsSet {
                params.set(name, value);
            } else {
                params.append(name, value);
            }
            Ok(HostValue::Str(params.to_query_string()))
        }
        Op::UrlSearchParamsDelete => {
            let mut params = url::SearchParams::parse(first_str("URLSearchParams")?);
            let name = str_at(args, 1, "a name")?;
            match args.get(2).and_then(HostArg::as_str) {
                Some(value) => params.delete_pair(name, value),
                None => params.delete(name),
            }
            Ok(HostValue::Str(params.to_query_string()))
        }
        Op::UrlSearchParamsSort => {
            let mut params = url::SearchParams::parse(first_str("URLSearchParams")?);
            params.sort();
            Ok(HostValue::Str(params.to_query_string()))
        }
        Op::UrlSearchParamsEntries => Ok(HostValue::Str(
            url::SearchParams::parse(first_str("URLSearchParams")?).entries_json(),
        )),
        Op::TextEncodeInto | Op::CryptoGetRandomValues => {
            unreachable!("handled in ibex2_host_call, which owns the mutable span")
        }
        Op::SubtleDigest
        | Op::SubtleImportKey
        | Op::SubtleExportKey
        | Op::SubtleGenerateKey
        | Op::SubtleSign
        | Op::SubtleVerify
        | Op::SubtleEncrypt
        | Op::SubtleDecrypt
        | Op::SubtleDeriveBits
        | Op::SubtleDeriveKey => unreachable!("handled by subtle_abi above"),
        _ => unreachable!("console and special ops returned above"),
    }
}

fn encode_multipart(args: &[HostArg<'_>]) -> Result<HostValue, HostError> {
    use crate::stdlib::multipart::{BorrowedFormData, EncodedMultipart};

    let invalid = || {
        HostError::InvalidArgument(
            "multipart encode expects a boundary and name/kind/value/filename/type tuples".into(),
        )
    };
    let boundary = args.first().and_then(HostArg::as_str).ok_or_else(invalid)?;
    if !(args.len() - 1).is_multiple_of(5) {
        return Err(invalid());
    }
    let mut form = BorrowedFormData::new();
    for part in args[1..].chunks_exact(5) {
        let name = part[0].as_str().ok_or_else(invalid)?;
        match &part[1] {
            HostArg::Number(0.0) => {
                form.append_text(name, part[2].as_str().ok_or_else(invalid)?);
            }
            HostArg::Number(1.0) => {
                form.append_file(
                    name,
                    part[2].as_bytes().ok_or_else(invalid)?,
                    part[3].as_str().ok_or_else(invalid)?,
                    part[4].as_str().ok_or_else(invalid)?,
                );
            }
            _ => return Err(invalid()),
        }
    }
    EncodedMultipart::with_borrowed_boundary(&form, boundary)
        .map(|encoded| HostValue::Bytes(encoded.into_bytes()))
        .map_err(|error| HostError::Failed(format!("TypeError: {error}")))
}

/// The single host-call entry point.
///
/// Returns 0 on success and 1 when the operation failed or was refused; `out`
/// receives the result or the error message either way. Any string or byte
/// buffer in `out` is Rust-owned and must be released with
/// `ibex2_host_release`.
///
/// # Safety
/// `argv` must point to `argc` initialized `AbiValue`s whose spans are valid
/// for this call, and `out` must be a valid writable pointer. Write-through
/// operations require exclusive, writable destination spans, disjoint from
/// the argument descriptors and `out`.
#[no_mangle]
pub unsafe extern "C" fn ibex2_host_call(
    state: *const crate::task::RuntimeState,
    op: u32,
    argv: *const AbiValue,
    argc: usize,
    out: *mut AbiValue,
) -> c_int {
    if out.is_null() {
        return -1;
    }
    *out = AbiValue::undefined();

    let raw = if argv.is_null() || argc == 0 {
        &[][..]
    } else {
        std::slice::from_raw_parts(argv, argc)
    };

    // Validate before borrowing mutably: unlike ordinary arguments this span
    // is written through. No shared slice into the buffer may coexist with it.
    // The binding passes an ArrayBuffer and intrinsic view offset/length,
    // never user-overridable TypedArray properties.
    if op == Op::CryptoGetRandomValues as u32 {
        let result = fill_random_view(raw);
        return match result {
            Ok(()) => 0,
            Err(err) => fail(out, &err.to_string()),
        };
    }

    let mut args = Vec::with_capacity(raw.len());
    for value in raw {
        match value.borrow() {
            Ok(value) => args.push(value),
            Err(err) => return fail(out, &err.to_string()),
        }
    }

    let state = crate::task::clone_queue(state);
    // @ref LLP 0057.000 — the shims call
    // icu.dll's number API through pointers the probe binds; no Intl
    // operation may reach the shims unless it passed.
    #[cfg(all(feature = "intl", windows))]
    if crate::host_opcodes::is_intl(op) {
        if let Err(reason) = crate::stdlib::intl_os::available() {
            return fail(out, &format!("Intl is unavailable: {reason}"));
        }
    }
    #[cfg(all(
        feature = "intl",
        any(target_os = "linux", ibex2_android_intl, windows)
    ))]
    if let Some(result) = crate::stdlib::intl::dispatch(op, &args, state.as_deref()) {
        return match result {
            Ok(value) => {
                *out = leak_value(value);
                0
            }
            Err(err) => fail(out, &err.to_string()),
        };
    }
    #[cfg(all(
        feature = "intl",
        any(target_os = "linux", ibex2_android_intl, windows)
    ))]
    if let Some(result) = crate::stdlib::intl_datetime::dispatch(op, &args, state.as_deref()) {
        return match result {
            Ok(value) => {
                *out = leak_value(value);
                0
            }
            Err(err) => fail(out, &err.to_string()),
        };
    }
    #[cfg(all(
        feature = "intl",
        any(target_os = "linux", ibex2_android_intl, windows)
    ))]
    if let Some(result) = crate::stdlib::intl_case::dispatch(op, &args) {
        return match result {
            Ok(value) => {
                *out = leak_value(value);
                0
            }
            Err(err) => fail(out, &err.to_string()),
        };
    }

    let Some(op) = Op::from_u32(op) else {
        return fail(out, &format!("unknown host op {op}"));
    };

    // encodeInto is the one op that writes through to the caller's buffer, so
    // it takes the mutable span here rather than through the shared immutable
    // argument vector. Arg 0 is the source string, arg 1 the destination.
    if op == Op::TextEncodeInto {
        let Some(source) = args.first().and_then(HostArg::as_str) else {
            return fail(out, "encodeInto expects a string source");
        };
        let Some(destination) = raw.get(1).copied().and_then(|value| value.borrow_mut()) else {
            return fail(out, "encodeInto expects a writable destination buffer");
        };
        let (read, written) = crate::stdlib::text::encode_into(source, destination);
        // (read, written) packed as the spec's two fields; the binding layer
        // turns this into { read, written }.
        *out = leak_value(HostValue::Str(format!("{read},{written}")));
        return 0;
    }

    match dispatch(op, &args, state.as_deref()) {
        Ok(value) => {
            *out = leak_value(value);
            0
        }
        Err(err) => fail(out, &err.to_string()),
    }
}

// SAFETY: same span validity and exclusive-write requirements as host_call.
unsafe fn fill_random_view(raw: &[AbiValue]) -> Result<(), HostError> {
    let invalid =
        || HostError::InvalidArgument("getRandomValues expects a buffer, offset and length".into());
    let buffer = raw
        .first()
        .filter(|v| v.tag == TAG_BYTES)
        .ok_or_else(invalid)?;
    let index = |i: usize| -> Result<usize, HostError> {
        let v = raw
            .get(i)
            .filter(|v| v.tag == TAG_NUMBER)
            .ok_or_else(invalid)?;
        if !v.number.is_finite()
            || v.number < 0.0
            || v.number.fract() != 0.0
            || v.number > 9_007_199_254_740_991.0
            || v.number >= usize::MAX as f64
        {
            return Err(invalid());
        }
        Ok(v.number as usize)
    };
    let offset = index(1)?;
    let length = index(2)?;
    if offset > buffer.len || length > buffer.len - offset {
        return Err(invalid());
    }
    // Enforce the quota before creating a writable borrow or touching entropy.
    crypto::check_length(length)?;
    if length == 0 {
        return Ok(());
    }
    if buffer.data.is_null() {
        return Err(invalid());
    }
    let destination = std::slice::from_raw_parts_mut((buffer.data as *mut u8).add(offset), length);
    crypto::get_random_values(destination)
}

fn fail(out: *mut AbiValue, message: &str) -> c_int {
    // SAFETY: callers check `out` for null before reaching here.
    unsafe { *out = leak_value(HostValue::Str(message.to_string())) };
    1
}

/// Move a value into a Rust allocation the shim borrows until it releases it.
#[doc(hidden)]
pub fn leak_value(value: HostValue) -> AbiValue {
    match value {
        HostValue::Undefined => AbiValue::undefined(),
        HostValue::Null => AbiValue {
            tag: TAG_NULL,
            ..AbiValue::undefined()
        },
        HostValue::Bool(b) => AbiValue {
            tag: TAG_BOOL,
            number: if b { 1.0 } else { 0.0 },
            ..AbiValue::undefined()
        },
        HostValue::Number(n) => AbiValue {
            tag: TAG_NUMBER,
            number: n,
            ..AbiValue::undefined()
        },
        HostValue::Str(text) => {
            let boxed = text.into_bytes().into_boxed_slice();
            let len = boxed.len();
            AbiValue {
                tag: TAG_STRING,
                number: 0.0,
                data: Box::into_raw(boxed) as *const c_uchar,
                len,
            }
        }
        HostValue::Bytes(bytes) => {
            let boxed = bytes.into_boxed_slice();
            let len = boxed.len();
            AbiValue {
                tag: TAG_BYTES,
                number: 0.0,
                data: Box::into_raw(boxed) as *const c_uchar,
                len,
            }
        }
    }
}

/// Build a grant set from a spec and hand ownership to the caller.
///
/// This is how authority becomes *carried* (LLP 0060 D1): the caller binds the
/// result to a binding at install time, and the binding passes it back on every
/// call. There is no way to ask for "the current grants" — no ambient lookup
/// exists, by construction.
///
/// # Safety
/// `spec` must be a NUL-terminated UTF-8 string. Release with
/// `ibex2_grants_destroy`.
#[no_mangle]
pub unsafe extern "C" fn ibex2_grants_create(spec: *const c_char) -> *const GrantSet {
    let spec = if spec.is_null() {
        ""
    } else {
        match std::ffi::CStr::from_ptr(spec).to_str() {
            Ok(text) => text,
            Err(_) => return std::ptr::null(),
        }
    };
    match GrantSet::parse(spec) {
        Ok(set) => std::sync::Arc::into_raw(std::sync::Arc::new(set)),
        Err(_) => std::ptr::null(),
    }
}

/// Retain a binding's grant independently of its installer's lifetime.
///
/// # Safety
/// `grants` must be null or a live Arc-backed grant returned by this ABI
/// (or `bindings::Context::grants_ptr`). Release with `ibex2_grants_destroy`.
#[no_mangle]
pub unsafe extern "C" fn ibex2_grants_retain(grants: *const GrantSet) -> *const GrantSet {
    if !grants.is_null() {
        std::sync::Arc::increment_strong_count(grants);
    }
    grants
}

/// # Safety
/// `grants` must come from `ibex2_grants_create`.
#[no_mangle]
pub unsafe extern "C" fn ibex2_grants_destroy(grants: *const GrantSet) {
    if !grants.is_null() {
        drop(std::sync::Arc::from_raw(grants));
    }
}

pub(crate) unsafe fn clone_grants(grants: *const GrantSet) -> Option<std::sync::Arc<GrantSet>> {
    if grants.is_null() {
        return None;
    }
    std::sync::Arc::increment_strong_count(grants);
    Some(std::sync::Arc::from_raw(grants))
}

/// Read a field from a stored response.
///
/// A `Response` crosses as a **handle**, not a value: §1.1 forbids serializing
/// at the boundary, and a response is a status plus headers plus a body. These
/// are the accessors the binding layer turns back into a `Response` object.
///
/// # Safety
/// `state` must be live; `out` must be writable.
#[no_mangle]
pub unsafe extern "C" fn ibex2_response_field(
    state: *const crate::task::RuntimeState,
    handle: f64,
    field: u32,
    name: *const AbiValue,
    out: *mut AbiValue,
) -> c_int {
    if out.is_null() {
        return -1;
    }
    *out = AbiValue::undefined();
    let Some(state) = crate::task::clone_queue(state) else {
        return fail(out, "no runtime state");
    };
    let handle = match valid_handle(handle) {
        Ok(handle) => handle,
        Err(err) => return fail(out, &err.to_string()),
    };
    if field == 8 {
        state.cancel_response(handle);
        return 0;
    }

    let result = state.with_response(handle, |response| match field {
        0 => Ok(HostValue::Number(f64::from(response.status))),
        1 => Ok(HostValue::Bool(response.ok())),
        2 => Ok(HostValue::Str(response.url.clone())),
        3 => {
            let wanted = match name.as_ref().and_then(|v| v.borrow().ok()) {
                Some(HostArg::Str(text)) => text.to_string(),
                _ => return Err(HostError::InvalidArgument("header name expected".into())),
            };
            Ok(match response.headers.get(&wanted) {
                Some(value) => HostValue::Str(value.to_string()),
                None => HostValue::Null,
            })
        }
        5 => Ok(HostValue::Bool(response.redirected)),
        // Every header as JSON pairs, so the binding can build a Headers
        // object once and the record can be released when the body is.
        7 => Ok(HostValue::Str(format!(
            "[{}]",
            response
                .headers
                .sorted_entries()
                .iter()
                .map(|(name, value)| format!(
                    "[{},{}]",
                    crate::stdlib::url::json_string(name),
                    crate::stdlib::url::json_string(value)
                ))
                .collect::<Vec<_>>()
                .join(",")
        ))),
        other => Err(HostError::InvalidArgument(format!(
            "unknown response field {other}"
        ))),
    });

    match result {
        Some(Ok(value)) => {
            *out = leak_value(value);
            0
        }
        Some(Err(err)) => fail(out, &err.to_string()),
        None => fail(out, "TypeError: unknown response handle"),
    }
}

include!("boundary_abi/async_tasks.rs");

/// Release a value produced by `ibex2_host_call`.
///
/// # Safety
/// `value` must be a value this module produced and not yet released.
#[no_mangle]
pub unsafe extern "C" fn ibex2_host_release(value: *mut AbiValue) {
    if value.is_null() {
        return;
    }
    let owned = &mut *value;
    if !owned.data.is_null() && owned.len > 0 {
        // slice_from_raw_parts_mut builds the fat pointer directly; going
        // through slice::from_raw_parts_mut would create a reference to memory
        // we are about to free.
        drop(Box::from_raw(std::ptr::slice_from_raw_parts_mut(
            owned.data as *mut u8,
            owned.len,
        )));
    }
    *owned = AbiValue::undefined();
}

/// Drain the console into a newline-joined `level:message` block.
///
/// A convenience for the spike's tests; the embedder drains structurally.
///
/// # Safety
/// The returned pointer must be freed with `ibex2_host_free_string`.
#[no_mangle]
pub unsafe extern "C" fn ibex2_console_drain() -> *mut c_char {
    let text = drain_console()
        .into_iter()
        .map(|record| format!("{}:{}", record.level.as_str(), record.message))
        .collect::<Vec<_>>()
        .join("\n");
    match std::ffi::CString::new(text) {
        Ok(text) => text.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

/// # Safety
/// `value` must come from `ibex2_console_drain`.
#[no_mangle]
pub unsafe extern "C" fn ibex2_host_free_string(value: *mut c_char) {
    if !value.is_null() {
        drop(std::ffi::CString::from_raw(value));
    }
}

/// How many environment variables this grant set may read.
///
/// `process.env` is built from this list at binding time rather than checked at
/// read time: the snapshot contains exactly the granted variables, so an
/// ungranted one is `undefined` because it is absent, not because a check
/// refused it. Authority carried by the binding (LLP 0060 D1), in its most
/// literal form.
///
/// # Safety
/// `grants` must come from `ibex2_grants_create` and still be alive.
#[no_mangle]
pub unsafe extern "C" fn ibex2_grants_env_count(grants: *const GrantSet) -> usize {
    match grants.as_ref() {
        Some(set) => set.readable_env().len(),
        None => 0,
    }
}

/// The name and current value of granted variable `index`.
///
/// Returns 0 and leaves the outputs null when the variable is not set in the
/// process environment, so `process.env.MISSING` is `undefined` as it is in
/// Node — a grant is permission to read, not a guarantee there is something
/// there.
///
/// # Safety
/// `grants` must be live; both out-pointers must be valid. The returned
/// strings are owned by the caller and freed with `ibex2_string_free`.
#[no_mangle]
pub unsafe extern "C" fn ibex2_grants_env_at(
    grants: *const GrantSet,
    index: usize,
    out_name: *mut *mut std::ffi::c_char,
    out_value: *mut *mut std::ffi::c_char,
) -> std::ffi::c_int {
    *out_name = std::ptr::null_mut();
    *out_value = std::ptr::null_mut();
    let Some(set) = grants.as_ref() else {
        return 0;
    };
    let names = set.readable_env();
    let Some(name) = names.get(index) else {
        return 0;
    };
    let Ok(value) = std::env::var(name) else {
        return 0;
    };
    let (Ok(name_c), Ok(value_c)) = (std::ffi::CString::new(*name), std::ffi::CString::new(value))
    else {
        return 0;
    };
    *out_name = name_c.into_raw();
    *out_value = value_c.into_raw();
    1
}

/// Release a string handed out by `ibex2_grants_env_at`.
///
/// # Safety
/// `value` must come from that function and be freed exactly once.
#[no_mangle]
pub unsafe extern "C" fn ibex2_string_free(value: *mut std::ffi::c_char) {
    if !value.is_null() {
        drop(std::ffi::CString::from_raw(value));
    }
}

#[cfg(test)]
mod fetch_header_tests {
    use super::*;
    use crate::stdlib::fetch::{Headers, Request, Transport};
    use crate::task::RuntimeState;
    use std::collections::BTreeMap;

    struct NoRequests;
    impl Transport for NoRequests {
        fn open(
            &self,
            _: &Request,
            _: &crate::stdlib::abort::AbortSignal,
        ) -> Result<crate::stdlib::fetch::StreamingResponse, HostError> {
            panic!("invalid headers reached the transport");
        }
    }

    #[test]
    fn every_external_host_opcode_has_one_dispatcher() {
        let mut claims: BTreeMap<u32, Vec<&host_opcodes::Assignment>> = BTreeMap::new();
        for assignment in host_opcodes::ALL {
            claims.entry(assignment.op).or_default().push(assignment);
            match assignment.owner {
                host_opcodes::Owner::Inline => assert_eq!(
                    Op::from_u32(assignment.op).map(|op| op as u32),
                    Some(assignment.op),
                    "{} is missing from the inline dispatcher",
                    assignment.name
                ),
                host_opcodes::Owner::Async => assert_eq!(
                    AsyncOp::from_u32(assignment.op).map(|op| op as u32),
                    Some(assignment.op),
                    "{} is missing from the async dispatcher",
                    assignment.name
                ),
                host_opcodes::Owner::IntlNumber
                | host_opcodes::Owner::IntlCase
                | host_opcodes::Owner::IntlDateTime => {
                    assert!(Op::from_u32(assignment.op).is_none());
                    assert!(AsyncOp::from_u32(assignment.op).is_none());
                }
            }
        }
        let collisions: Vec<_> = claims
            .into_iter()
            .filter(|(_, assignments)| assignments.len() > 1)
            .map(|(op, assignments)| {
                (
                    op,
                    assignments
                        .into_iter()
                        .map(|assignment| assignment.name)
                        .collect::<Vec<_>>(),
                )
            })
            .collect();
        assert!(
            collisions.is_empty(),
            "host opcode collisions: {collisions:?}"
        );

        // This is the JavaScript entry path the Rust-only collision check used
        // to miss. Parsing is intentionally strict: replacing a numeric literal
        // or changing a binding requires changing the declarative registry too.
        let mut cpp = Vec::new();
        for line in include_str!("bindings/install.cc").lines() {
            let line = line.trim();
            let Some(call) = line
                .strip_prefix("set_group_binding(")
                .and_then(|line| line.strip_suffix(");"))
            else {
                continue;
            };
            let fields: Vec<_> = call.split(',').map(str::trim).collect();
            assert_eq!(
                fields.len(),
                5,
                "unparseable set_group_binding call: {line}"
            );
            cpp.push(host_opcodes::JsiBinding {
                target: fields[1],
                name: fields[2].trim_matches('"'),
                op: fields[3]
                    .parse()
                    .unwrap_or_else(|_| panic!("non-numeric set_group_binding opcode: {line}")),
            });
        }
        cpp.sort();
        let mut registry = host_opcodes::JSI_SYNC_BINDINGS.to_vec();
        registry.sort();
        assert_eq!(
            cpp, registry,
            "grouped JSI bindings differ from the opcode registry"
        );
    }

    #[test]
    fn fetch_validates_the_contents_of_a_registered_header_list() {
        // The engine normally validates on append. Native embedders can
        // populate the same registry, so a known handle is not validation.
        let state = RuntimeState::new(Box::new(NoRequests));
        let mut failures = Vec::new();
        for (name, value) in [
            ("", "value"),
            ("bad name", "value"),
            ("colon:", "value"),
            ("x", "bad\r\ninjection"),
            ("x", "bad\rvalue"),
            ("x", "bad\nvalue"),
            ("x", "bad\0value"),
            ("x", "\u{100}"),
        ] {
            let mut headers = Headers::new();
            headers.set(name, value);
            let args = [
                HostValue::Str("http://127.0.0.1/".into()),
                HostValue::Undefined,
                HostValue::Undefined,
                HostValue::Undefined,
                HostValue::Number(state.store_headers(headers) as f64),
            ];
            let result = snapshot_fetch_headers(&args, &state);
            if !matches!(result, Err(HostError::InvalidArgument(_))) {
                failures.push(format!("{name:?}: {value:?}: {result:?}"));
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }
}
