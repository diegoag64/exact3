//! Session-owned host callbacks installed on each fresh QuickJS-NG call context
//! (`console`, session-owned `crypto`, and WHATWG `URL`; LLP 1198 D3).

use crate::codec::js_to_rust_string;
use exact_data::crypto::{self, AgentStream, Sha};
use rquickjs_sys::{self as qjs, c_char, c_int, JSContext, JSValue, JS_EXCEPTION, JS_UNDEFINED};
use std::ffi::CString;

/// Session-scoped randomness state: zero process-global `AGENT` sharing across sessions.
pub(crate) struct SessionCrypto {
    agent: Option<AgentStream>,
}

impl SessionCrypto {
    pub(crate) fn new(agent_seed: Option<u64>) -> Self {
        Self {
            agent: agent_seed.map(|seed| AgentStream::new(seed, "typescript")),
        }
    }

    pub(crate) fn fill(&mut self, out: &mut [u8]) -> Result<(), String> {
        if out.len() > crypto::MAX_RANDOM_BYTES {
            return Err(format!(
                "getRandomValues exceeds {} bytes",
                crypto::MAX_RANDOM_BYTES
            ));
        }
        if let Some(stream) = self.agent.as_mut() {
            stream.fill(out);
            return Ok(());
        }
        fill_os_random(out)
    }
}

#[cfg(unix)]
fn fill_os_random(out: &mut [u8]) -> Result<(), String> {
    use std::io::Read;
    let mut f = std::fs::File::open("/dev/urandom").map_err(|e| e.to_string())?;
    f.read_exact(out).map_err(|e| e.to_string())
}

#[cfg(not(unix))]
fn fill_os_random(out: &mut [u8]) -> Result<(), String> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(1, |d| d.as_nanos() as u64);
    AgentStream::new(now, "os").fill(out);
    Ok(())
}

pub(crate) struct CallHostState<'a> {
    pub(crate) crypto: &'a mut SessionCrypto,
    pub(crate) entropy_draws: u64,
    pub(crate) console_lines: Vec<String>,
}

pub(crate) unsafe fn install_host_hooks(ctx: *mut JSContext) {
    let global = qjs::JS_GetGlobalObject(ctx);
    let hooks: [(&[u8], c_int, qjs::JSCFunction); 5] = [
        (b"__exact_console\0", 2, Some(js_exact_console)),
        (b"__exact_random_bytes\0", 1, Some(js_exact_random_bytes)),
        (b"__exact_random_uuid\0", 0, Some(js_exact_random_uuid)),
        (b"__exact_sha_digest\0", 2, Some(js_exact_sha_digest)),
        (b"__exact_url_parse\0", 2, Some(js_exact_url_parse)),
    ];
    for (name, arity, func) in hooks {
        let name_ptr = name.as_ptr() as *const c_char;
        let f = qjs::JS_NewCFunction2(
            ctx,
            func,
            name_ptr,
            arity,
            qjs::JSCFunctionEnum_JS_CFUNC_generic,
            0,
        );
        qjs::JS_SetPropertyStr(ctx, global, name_ptr, f);
    }
    qjs::JS_FreeValue(ctx, global);
}

unsafe fn throw_type_error(ctx: *mut JSContext, msg: &str) -> JSValue {
    let c = CString::new(msg).unwrap_or_else(|_| CString::new("host error").unwrap());
    let fmt = b"%s\0".as_ptr() as *const c_char;
    qjs::JS_ThrowTypeError(ctx, fmt, c.as_ptr())
}

unsafe fn throw_internal_error(ctx: *mut JSContext, msg: &str) -> JSValue {
    let c = CString::new(msg).unwrap_or_else(|_| CString::new("host error").unwrap());
    let fmt = b"%s\0".as_ptr() as *const c_char;
    qjs::JS_ThrowInternalError(ctx, fmt, c.as_ptr())
}

unsafe extern "C" fn js_exact_console(
    ctx: *mut JSContext,
    _this: JSValue,
    argc: c_int,
    argv: *mut JSValue,
) -> JSValue {
    let opaque = qjs::JS_GetContextOpaque(ctx);
    if opaque.is_null() || argc < 2 {
        return JS_UNDEFINED;
    }
    let state = &mut *(opaque as *mut CallHostState<'_>);
    let args = std::slice::from_raw_parts(argv, argc as usize);
    if let (Ok(lvl), Ok(msg)) = (
        js_to_rust_string(ctx, args[0]),
        js_to_rust_string(ctx, args[1]),
    ) {
        state.console_lines.push(format!("[{lvl}] {msg}"));
    }
    JS_UNDEFINED
}

unsafe extern "C" fn js_exact_random_bytes(
    ctx: *mut JSContext,
    _this: JSValue,
    argc: c_int,
    argv: *mut JSValue,
) -> JSValue {
    let opaque = qjs::JS_GetContextOpaque(ctx);
    if opaque.is_null() || argc < 1 {
        return throw_type_error(ctx, "missing Uint8Array");
    }
    let state = &mut *(opaque as *mut CallHostState<'_>);
    let arg = *argv;
    let (mut off, mut len, mut bpe) = (0 as qjs::size_t, 0 as qjs::size_t, 0 as qjs::size_t);
    let ab = qjs::JS_GetTypedArrayBuffer(ctx, arg, &mut off, &mut len, &mut bpe);
    if qjs::JS_IsException(ab) {
        return JS_EXCEPTION;
    }
    let mut ab_len: qjs::size_t = 0;
    let buf = qjs::JS_GetArrayBuffer(ctx, &mut ab_len, ab);
    qjs::JS_FreeValue(ctx, ab);
    let (off, len, ab_len) = (off as usize, len as usize, ab_len as usize);
    if buf.is_null() || off.saturating_add(len) > ab_len {
        return throw_type_error(ctx, "detached buffer");
    }
    let slice = if len == 0 {
        &mut []
    } else {
        std::slice::from_raw_parts_mut(buf.add(off), len)
    };
    match state.crypto.fill(slice) {
        Ok(()) => {
            if len > 0 {
                state.entropy_draws += 1;
            }
            JS_UNDEFINED
        }
        Err(e) => throw_internal_error(ctx, &e),
    }
}

unsafe extern "C" fn js_exact_random_uuid(
    ctx: *mut JSContext,
    _this: JSValue,
    _argc: c_int,
    _argv: *mut JSValue,
) -> JSValue {
    let opaque = qjs::JS_GetContextOpaque(ctx);
    if opaque.is_null() {
        return throw_internal_error(ctx, "crypto unavailable");
    }
    let state = &mut *(opaque as *mut CallHostState<'_>);
    let mut bytes = [0u8; 16];
    match state.crypto.fill(&mut bytes) {
        Ok(()) => {
            state.entropy_draws += 1;
            let uuid = crypto::format_uuid(bytes);
            qjs::JS_NewStringLen(
                ctx,
                uuid.as_ptr() as *const c_char,
                uuid.len() as qjs::size_t,
            )
        }
        Err(e) => throw_internal_error(ctx, &e),
    }
}

unsafe extern "C" fn js_exact_sha_digest(
    ctx: *mut JSContext,
    _this: JSValue,
    argc: c_int,
    argv: *mut JSValue,
) -> JSValue {
    if argc < 2 {
        return throw_type_error(ctx, "missing digest arguments");
    }
    let args = std::slice::from_raw_parts(argv, argc as usize);
    let Ok(alg) = js_to_rust_string(ctx, args[0]) else {
        return JS_EXCEPTION;
    };
    let sha = match alg.to_ascii_uppercase().as_str() {
        "SHA-256" => Sha::Sha256,
        "SHA-384" => Sha::Sha384,
        "SHA-512" => Sha::Sha512,
        other => return throw_type_error(ctx, &format!("unsupported digest algorithm: {other}")),
    };
    let (mut off, mut len, mut bpe) = (0 as qjs::size_t, 0 as qjs::size_t, 0 as qjs::size_t);
    let ab = qjs::JS_GetTypedArrayBuffer(ctx, args[1], &mut off, &mut len, &mut bpe);
    if qjs::JS_IsException(ab) {
        return JS_EXCEPTION;
    }
    let mut ab_len: qjs::size_t = 0;
    let buf = qjs::JS_GetArrayBuffer(ctx, &mut ab_len, ab);
    qjs::JS_FreeValue(ctx, ab);
    let (off, len, ab_len) = (off as usize, len as usize, ab_len as usize);
    if buf.is_null() || off.saturating_add(len) > ab_len {
        return throw_type_error(ctx, "detached buffer");
    }
    let input = if len == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(buf.add(off), len)
    };
    let digest = crypto::digest(sha, input);
    qjs::JS_NewArrayBufferCopy(ctx, digest.as_ptr(), digest.len() as qjs::size_t)
}

unsafe extern "C" fn js_exact_url_parse(
    ctx: *mut JSContext,
    _this: JSValue,
    argc: c_int,
    argv: *mut JSValue,
) -> JSValue {
    if argc < 2 {
        return throw_type_error(ctx, "missing URL input");
    }
    let args = std::slice::from_raw_parts(argv, argc as usize);
    let Ok(input) = js_to_rust_string(ctx, args[0]) else {
        return JS_EXCEPTION;
    };
    let parsed = if qjs::JS_IsNull(args[1]) || qjs::JS_IsUndefined(args[1]) {
        url::Url::parse(&input)
    } else {
        let Ok(base) = js_to_rust_string(ctx, args[1]) else {
            return JS_EXCEPTION;
        };
        url::Url::parse(&base).and_then(|b| b.join(&input))
    };
    let u = match parsed {
        Ok(u) => u,
        Err(e) => return throw_type_error(ctx, &format!("Invalid URL: {e}")),
    };
    let protocol = format!("{}:", u.scheme());
    let hostname = u.host_str().unwrap_or_default().to_string();
    let port = u.port().map(|p| p.to_string()).unwrap_or_default();
    let host = if port.is_empty() {
        hostname.clone()
    } else {
        format!("{hostname}:{port}")
    };
    let search = u
        .query()
        .filter(|q| !q.is_empty())
        .map(|q| format!("?{q}"))
        .unwrap_or_default();
    let hash = u
        .fragment()
        .filter(|f| !f.is_empty())
        .map(|f| format!("#{f}"))
        .unwrap_or_default();
    let origin = u.origin().ascii_serialization();
    let parts = [
        u.as_str(),
        &protocol,
        &host,
        &hostname,
        &port,
        u.path(),
        &search,
        &hash,
        &origin,
    ];
    let arr = qjs::JS_NewArray(ctx);
    if qjs::JS_IsException(arr) {
        return JS_EXCEPTION;
    }
    for (idx, part) in parts.iter().enumerate() {
        let s = qjs::JS_NewStringLen(
            ctx,
            part.as_ptr() as *const c_char,
            part.len() as qjs::size_t,
        );
        if qjs::JS_IsException(s) || qjs::JS_SetPropertyUint32(ctx, arr, idx as u32, s) < 0 {
            qjs::JS_FreeValue(ctx, arr);
            return JS_EXCEPTION;
        }
    }
    arr
}
