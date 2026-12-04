//! Session-owned host callbacks wired into each fresh Thin Hermes call runtime
//! (`console`, session-owned `crypto`, and WHATWG `URL`; LLP 1198 D3).

use crate::wire::push_str;
use exact_data::crypto::{self, AgentStream, Sha};
use exact_hermes_sys::{exact_hermes_bytes_alloc, ExactBytesOut, ExactHostCallbacks};
use std::ffi::{c_char, c_void};

const CONSOLE_BYTES_PER_CALL: usize = 64 * 1024;
const CONSOLE_TRUNCATED: &str = "[console truncated]";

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
    crypto: &'a mut SessionCrypto,
    pub(crate) entropy_draws: u64,
    pub(crate) console_lines: Vec<String>,
    console_left: Option<usize>,
    #[cfg(debug_assertions)]
    pub(crate) diagnostic: Option<String>,
}

impl<'a> CallHostState<'a> {
    pub(crate) fn new(crypto: &'a mut SessionCrypto) -> Self {
        Self {
            crypto,
            entropy_draws: 0,
            #[cfg(debug_assertions)]
            diagnostic: None,
            console_lines: Vec::new(),
            console_left: Some(CONSOLE_BYTES_PER_CALL - CONSOLE_TRUNCATED.len()),
        }
    }

    pub(crate) fn callbacks(&mut self) -> ExactHostCallbacks {
        ExactHostCallbacks {
            ctx: (self as *mut Self).cast::<c_void>(),
            console_fn: Some(cb_console),
            #[cfg(debug_assertions)]
            diagnostic_fn: self.diagnostic.is_some().then_some(cb_record_diagnostic),
            #[cfg(not(debug_assertions))]
            diagnostic_fn: None,
            random_bytes_fn: Some(cb_random_bytes),
            random_uuid_fn: Some(cb_random_uuid),
            sha_digest_fn: Some(cb_sha_digest),
            url_parse_fn: Some(cb_url_parse),
        }
    }
}

unsafe fn write_c_err(buf: *mut c_char, cap: usize, msg: &str) {
    if buf.is_null() || cap == 0 {
        return;
    }
    let bytes = msg.as_bytes();
    let n = bytes.len().min(cap - 1);
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), buf.cast::<u8>(), n);
    *buf.add(n) = 0;
}

#[cfg(debug_assertions)]
unsafe extern "C" fn cb_record_diagnostic(
    ctx: *mut c_void,
    _: *const u8,
    _: usize,
    msg: *const u8,
    len: usize,
) {
    let state = &mut *ctx.cast::<CallHostState<'_>>();
    let text = std::str::from_utf8(std::slice::from_raw_parts(msg, len)).unwrap_or("");
    if let Some(diagnostic) = &mut state.diagnostic {
        diagnostic.push_str(text);
    }
}

unsafe extern "C" fn cb_console(
    ctx: *mut c_void,
    level: *const u8,
    level_len: usize,
    msg: *const u8,
    msg_len: usize,
) {
    if ctx.is_null() {
        return;
    }
    let state = &mut *ctx.cast::<CallHostState<'_>>();
    let Some(left) = state.console_left else {
        return;
    };
    // Include the brackets, separating space and fallback level before allocating the line.
    let line_bytes = level_len
        .max("log".len())
        .saturating_add(msg_len)
        .saturating_add(3);
    state.console_left = left.checked_sub(line_bytes);
    if state.console_left.is_none() {
        state.console_lines.push(CONSOLE_TRUNCATED.into());
        return;
    }
    let lvl = if level.is_null() {
        "log"
    } else {
        std::str::from_utf8(std::slice::from_raw_parts(level, level_len)).unwrap_or("log")
    };
    let text = if msg.is_null() {
        ""
    } else {
        std::str::from_utf8(std::slice::from_raw_parts(msg, msg_len)).unwrap_or("")
    };
    state.console_lines.push(format!("[{lvl}] {text}"));
}

unsafe extern "C" fn cb_random_bytes(
    ctx: *mut c_void,
    out_buf: *mut u8,
    len: usize,
    err_buf: *mut c_char,
    err_cap: usize,
) -> i32 {
    if ctx.is_null() {
        write_c_err(err_buf, err_cap, "crypto unavailable");
        return -1;
    }
    let state = &mut *ctx.cast::<CallHostState<'_>>();
    let slice = if len == 0 || out_buf.is_null() {
        &mut []
    } else {
        std::slice::from_raw_parts_mut(out_buf, len)
    };
    match state.crypto.fill(slice) {
        Ok(()) => {
            if len > 0 {
                state.entropy_draws += 1;
            }
            0
        }
        Err(e) => {
            write_c_err(err_buf, err_cap, &e);
            -1
        }
    }
}

unsafe extern "C" fn cb_random_uuid(
    ctx: *mut c_void,
    out_uuid: *mut u8,
    out_cap: usize,
    err_buf: *mut c_char,
    err_cap: usize,
) -> i32 {
    if ctx.is_null() || out_uuid.is_null() {
        write_c_err(err_buf, err_cap, "crypto unavailable");
        return -1;
    }
    let state = &mut *ctx.cast::<CallHostState<'_>>();
    let mut bytes = [0u8; 16];
    match state.crypto.fill(&mut bytes) {
        Ok(()) => {
            state.entropy_draws += 1;
            let uuid = crypto::format_uuid(bytes);
            let ub = uuid.as_bytes();
            if ub.len() > out_cap {
                write_c_err(err_buf, err_cap, "uuid buffer too small");
                return -1;
            }
            std::ptr::copy_nonoverlapping(ub.as_ptr(), out_uuid, ub.len());
            ub.len() as i32
        }
        Err(e) => {
            write_c_err(err_buf, err_cap, &e);
            -1
        }
    }
}

unsafe extern "C" fn cb_sha_digest(
    _ctx: *mut c_void,
    alg: *const u8,
    alg_len: usize,
    data: *const u8,
    data_len: usize,
    out_buf: *mut u8,
    out_cap: usize,
    err_buf: *mut c_char,
    err_cap: usize,
) -> i32 {
    let alg_str = if alg.is_null() {
        ""
    } else {
        std::str::from_utf8(std::slice::from_raw_parts(alg, alg_len)).unwrap_or("")
    };
    let sha = match alg_str.to_ascii_uppercase().as_str() {
        "SHA-256" => Sha::Sha256,
        "SHA-384" => Sha::Sha384,
        "SHA-512" => Sha::Sha512,
        other => {
            write_c_err(
                err_buf,
                err_cap,
                &format!("unsupported digest algorithm: {other}"),
            );
            return -1;
        }
    };
    let input = if data_len == 0 || data.is_null() {
        &[]
    } else {
        std::slice::from_raw_parts(data, data_len)
    };
    let digest = crypto::digest(sha, input);
    if digest.len() > out_cap || out_buf.is_null() {
        write_c_err(err_buf, err_cap, "digest buffer too small");
        return -1;
    }
    std::ptr::copy_nonoverlapping(digest.as_ptr(), out_buf, digest.len());
    digest.len() as i32
}

unsafe extern "C" fn cb_url_parse(
    _ctx: *mut c_void,
    input: *const u8,
    input_len: usize,
    base: *const u8,
    base_len: usize,
    has_base: bool,
    out_parts: *mut ExactBytesOut,
    err_buf: *mut c_char,
    err_cap: usize,
) -> i32 {
    let input_str = if input.is_null() {
        ""
    } else {
        match std::str::from_utf8(std::slice::from_raw_parts(input, input_len)) {
            Ok(s) => s,
            Err(e) => {
                write_c_err(err_buf, err_cap, &format!("Invalid URL: {e}"));
                return -1;
            }
        }
    };
    let parsed = if has_base && !base.is_null() {
        match std::str::from_utf8(std::slice::from_raw_parts(base, base_len)) {
            Ok(b) => url::Url::parse(b).and_then(|u| u.join(input_str)),
            Err(e) => {
                write_c_err(err_buf, err_cap, &format!("Invalid base URL: {e}"));
                return -1;
            }
        }
    } else {
        url::Url::parse(input_str)
    };
    let u = match parsed {
        Ok(u) => u,
        Err(e) => {
            write_c_err(err_buf, err_cap, &format!("Invalid URL: {e}"));
            return -1;
        }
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
    let mut encoded = Vec::new();
    for part in [
        u.as_str(),
        &protocol,
        &host,
        &hostname,
        &port,
        u.path(),
        &search,
        &hash,
        &origin,
    ] {
        push_str(&mut encoded, part);
    }
    let dst = exact_hermes_bytes_alloc(out_parts, encoded.len());
    if dst.is_null() && !encoded.is_empty() {
        write_c_err(err_buf, err_cap, "allocation failed");
        return -1;
    }
    if !encoded.is_empty() {
        std::ptr::copy_nonoverlapping(encoded.as_ptr(), dst, encoded.len());
    }
    0
}
