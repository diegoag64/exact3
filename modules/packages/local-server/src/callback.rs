//! Loopback-only HTTP server that captures one OAuth redirect for `@exact/local-server`
//! (LLP 1172.008 E2/E9, LLP 1209.003 D1).
//!
//! One worker thread blocks in `accept` and serves one connection at a time. Each
//! connection has one absolute deadline from accept to the written response; a client
//! that trickles bytes cannot extend it. `shutdown()` interrupts the connection being
//! served, wakes the idle worker through a pair made when the server was created
//! (`wake`), and joins; it opens no socket or descriptor, so it cannot hang when none is
//! left, on Unix or Windows.
#![forbid(unsafe_code)]

use crate::wake::{self, Ready, WakeReceiver, WakeSender};
use crate::{validate_loopback_ip, LocalServerError};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// Largest request head the callback server reads (16 KiB); a larger one is answered 413.
pub const MAX_HTTP_REQUEST_BYTES: usize = 16 * 1024;
/// One absolute deadline per connection, from accept until the response is written.
pub const CONNECTION_DEADLINE: Duration = Duration::from_millis(2_000);
/// The end of the deadline kept for writing the response, so a request still unread
/// when reading stops is answered 408 before the deadline.
const RESPONSE_RESERVE: Duration = Duration::from_millis(250);
/// Longest redirect URI a callback server is bound for (the `address` field's bound).
pub const MAX_REDIRECT_URI_BYTES: usize = 512;
/// Pause after a failed `accept` (descriptor exhaustion), so a persistent failure cannot spin.
const ACCEPT_ERROR_BACKOFF: Duration = Duration::from_millis(50);

/// Validated single-use OAuth callback payload captured on a loopback HTTP listener.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OAuthCallbackHit {
    pub path: String,
    pub code: Option<String>,
    pub state: String,
    pub error: Option<String>,
    pub params: BTreeMap<String, String>,
}

/// What the worker shares with the server that owns it (no process-wide state, P12).
#[derive(Default)]
struct Shared {
    shutdown: AtomicBool,
    /// A handle on the connection being served, so `shutdown()` can interrupt its read.
    serving: Mutex<Option<TcpStream>>,
    #[cfg(any(test, debug_assertions))]
    wakeups: std::sync::atomic::AtomicU64,
}

impl Shared {
    fn stopping(&self) -> bool {
        self.shutdown.load(Ordering::SeqCst)
    }

    /// Records one return from `accept` (development and test builds only, W10).
    fn woke(&self) {
        #[cfg(any(test, debug_assertions))]
        self.wakeups.fetch_add(1, Ordering::Relaxed);
    }

    /// Publishes the connection about to be served; false when shutdown already began.
    fn begin_serving(&self, stream: &TcpStream) -> bool {
        let mut serving = self.serving.lock().unwrap_or_else(PoisonError::into_inner);
        if self.stopping() {
            return false;
        }
        *serving = stream.try_clone().ok();
        true
    }

    fn end_serving(&self) {
        *self.serving.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

/// The request the server answers 200: its path, the expected `state`, and its own port.
struct CallbackRule {
    path: String,
    expected_state: String,
    port: u16,
}

/// Real threaded loopback-only HTTP server capturing a single nonce-validated OAuth return.
pub struct LoopbackOAuthServer {
    addr: SocketAddr,
    callback_path: String,
    shared: Arc<Shared>,
    /// Taken and closed by `shutdown()`.
    wake: Option<WakeSender>,
    rx: mpsc::Receiver<OAuthCallbackHit>,
    worker: Option<JoinHandle<()>>,
}

impl LoopbackOAuthServer {
    /// Validates the path and the redirect URI's length, then binds a loopback port and
    /// starts the worker. Nothing is bound when validation refuses.
    pub fn bind(
        host: &str,
        port: u16,
        callback_path: impl AsRef<str>,
        expected_state: impl AsRef<str>,
    ) -> Result<Self, LocalServerError> {
        let (callback_path, expected_state) = (callback_path.as_ref(), expected_state.as_ref());
        let ip = validate_loopback_ip(host)?;
        if expected_state.is_empty() {
            return Err(LocalServerError::InvalidArgument(
                "OAuth expected_state nonce must not be empty".into(),
            ));
        }
        let callback_path = validate_redirect(ip, callback_path)?;
        let listener =
            TcpListener::bind((ip, port)).map_err(|e| LocalServerError::Io(e.to_string()))?;
        let addr = listener
            .local_addr()
            .map_err(|e| LocalServerError::Io(e.to_string()))?;
        let (wake, waiter) =
            wake::pair(&listener).map_err(|e| LocalServerError::Io(e.to_string()))?;
        let shared = Arc::new(Shared::default());
        let worker_shared = Arc::clone(&shared);
        let rule = CallbackRule {
            path: callback_path.clone(),
            expected_state: expected_state.to_string(),
            port: addr.port(),
        };
        let (tx, rx) = mpsc::channel();
        let worker = thread::Builder::new()
            .name(format!("exact-local-server-{}", addr.port()))
            .spawn(move || run_accept_loop(listener, &waiter, &worker_shared, &rule, &tx))
            .map_err(|e| LocalServerError::Io(e.to_string()))?;
        Ok(Self {
            addr,
            callback_path,
            shared,
            wake: Some(wake),
            rx,
            worker: Some(worker),
        })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.addr
    }

    pub fn redirect_uri(&self) -> String {
        redirect_uri(self.addr, &self.callback_path)
    }

    /// Blocks up to `timeout` waiting for the single valid OAuth callback.
    pub fn await_callback(&self, timeout: Duration) -> Result<OAuthCallbackHit, LocalServerError> {
        self.rx
            .recv_timeout(timeout)
            .map_err(|_| LocalServerError::Io("timed out waiting for OAuth callback".into()))
    }

    /// Returns from `accept` the worker has made so far (development and test builds, W10).
    #[cfg(any(test, debug_assertions))]
    pub fn accept_wakeups(&self) -> u64 {
        self.shared.wakeups.load(Ordering::Relaxed)
    }

    /// Stops the worker: interrupts the connection being served, wakes the worker
    /// without opening a descriptor (a byte, then the wake end closed), joins.
    pub fn shutdown(&mut self) {
        let Some(worker) = self.worker.take() else {
            return;
        };
        self.shared.shutdown.store(true, Ordering::SeqCst);
        let serving = self
            .shared
            .serving
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(stream) = serving {
            let _ = stream.shutdown(Shutdown::Both);
        }
        if let Some(wake) = self.wake.take() {
            wake.wake();
        }
        let _ = worker.join();
    }
}

impl Drop for LoopbackOAuthServer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn redirect_uri(addr: SocketAddr, path: &str) -> String {
    format!("{}{path}", crate::loopback_origin(addr))
}

/// Checks a callback path and that its redirect URI, on any port of `ip`, stays within
/// `MAX_REDIRECT_URI_BYTES`; returns the path.
pub fn validate_redirect(ip: IpAddr, path: &str) -> Result<String, LocalServerError> {
    let path = validate_callback_path(path)?;
    let widest = redirect_uri(SocketAddr::new(ip, u16::MAX), &path);
    if widest.len() > MAX_REDIRECT_URI_BYTES {
        return Err(LocalServerError::InvalidArgument(format!(
            "redirect URI may reach {} bytes; the bound is {MAX_REDIRECT_URI_BYTES}",
            widest.len()
        )));
    }
    Ok(path)
}

/// Accepts a path of RFC 3986 path characters beginning with `/`; refuses a query,
/// a fragment, whitespace, control characters and `..` segments.
pub fn validate_callback_path(path: &str) -> Result<String, LocalServerError> {
    let refuse = |why: &str| {
        Err(LocalServerError::InvalidArgument(format!(
            "callback path {path:?} {why}"
        )))
    };
    if !path.starts_with('/') {
        return refuse("must begin with '/'");
    }
    if path.split('/').any(|segment| segment == "..") {
        return refuse("must not contain '..' segments");
    }
    let allowed = |b: u8| b.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:@/%".contains(&b);
    if !path.bytes().all(allowed) {
        return refuse("holds a character outside RFC 3986 path characters");
    }
    Ok(path.to_string())
}

fn run_accept_loop(
    listener: TcpListener,
    waiter: &WakeReceiver,
    shared: &Shared,
    rule: &CallbackRule,
    tx: &mpsc::Sender<OAuthCallbackHit>,
) {
    let mut captured = false;
    while !shared.stopping() {
        match waiter.wait(&listener) {
            Ok(Ready::Woken) => break,
            Ok(Ready::Listener) => {}
            Err(_) => {
                thread::sleep(ACCEPT_ERROR_BACKOFF);
                continue;
            }
        }
        let accepted = listener.accept();
        shared.woke();
        if shared.stopping() {
            break;
        }
        let stream = match accepted {
            Ok((stream, _peer)) => stream,
            Err(e) if e.kind() == ErrorKind::WouldBlock => continue,
            Err(_) => {
                thread::sleep(ACCEPT_ERROR_BACKOFF);
                continue;
            }
        };
        if !shared.begin_serving(&stream) {
            break;
        }
        if serve_connection(stream, rule, captured, tx, &shared.shutdown) {
            captured = true;
        }
        shared.end_serving();
    }
}

/// Serves one connection within `CONNECTION_DEADLINE`; true when it captured the callback.
fn serve_connection(
    mut stream: TcpStream,
    rule: &CallbackRule,
    already_captured: bool,
    tx: &mpsc::Sender<OAuthCallbackHit>,
    shutdown: &AtomicBool,
) -> bool {
    let deadline = Instant::now() + CONNECTION_DEADLINE;
    let _ = stream.set_nonblocking(false);
    let head = match read_request_head(&mut stream, deadline - RESPONSE_RESERVE, shutdown) {
        Ok(head) => head,
        Err(ReadHeadError::Shutdown) => return false,
        Err(err) => {
            let (status, reason, body) = err.response();
            write_http_response(&mut stream, deadline, status, reason, body);
            return false;
        }
    };
    let hit = match evaluate_request(&head, rule, already_captured) {
        Ok(hit) => hit,
        Err((status, reason, body)) => {
            write_http_response(&mut stream, deadline, status, reason, body);
            return false;
        }
    };
    if tx.send(hit).is_err() {
        write_http_response(
            &mut stream,
            deadline,
            410,
            "Gone",
            "callback receiver closed",
        );
        return false;
    }
    write_http_response(
        &mut stream,
        deadline,
        200,
        "OK",
        "Authentication complete. You may close this window.",
    );
    true
}

/// Why a request head was not read.
#[derive(Debug, PartialEq, Eq)]
pub enum ReadHeadError {
    TooLarge,
    Malformed,
    TimedOut,
    Shutdown,
}

impl ReadHeadError {
    fn response(&self) -> (u16, &'static str, &'static str) {
        match self {
            Self::TooLarge => (413, "Payload Too Large", "request too large"),
            Self::TimedOut => (408, "Request Timeout", "request not received in time"),
            Self::Malformed | Self::Shutdown => (400, "Bad Request", "malformed HTTP request"),
        }
    }
}

/// Reads a request head through `\r\n\r\n` before `deadline`, however the bytes arrive.
pub fn read_request_head(
    stream: &mut TcpStream,
    deadline: Instant,
    shutdown: &AtomicBool,
) -> Result<Vec<u8>, ReadHeadError> {
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    loop {
        if shutdown.load(Ordering::SeqCst) {
            return Err(ReadHeadError::Shutdown);
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(ReadHeadError::TimedOut);
        }
        stream
            .set_read_timeout(Some(remaining))
            .map_err(|_| ReadHeadError::Malformed)?;
        match stream.read(&mut chunk) {
            Ok(0) if shutdown.load(Ordering::SeqCst) => return Err(ReadHeadError::Shutdown),
            Ok(0) => return Err(ReadHeadError::Malformed),
            Ok(n) => {
                if buf.len() + n > MAX_HTTP_REQUEST_BYTES {
                    return Err(ReadHeadError::TooLarge);
                }
                let from = buf.len().saturating_sub(3);
                buf.extend_from_slice(&chunk[..n]);
                if buf[from..].windows(4).any(|w| w == b"\r\n\r\n") {
                    return Ok(buf);
                }
            }
            Err(e)
                if matches!(
                    e.kind(),
                    ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                ) => {}
            Err(_) if shutdown.load(Ordering::SeqCst) => return Err(ReadHeadError::Shutdown),
            Err(_) => return Err(ReadHeadError::Malformed),
        }
    }
}

type Refusal = (u16, &'static str, &'static str);

const BAD_REQUEST: &str = "Bad Request";

/// Decides one request head: the captured callback, or the status that refuses it.
fn evaluate_request(
    raw: &[u8],
    rule: &CallbackRule,
    already_captured: bool,
) -> Result<OAuthCallbackHit, Refusal> {
    let head = std::str::from_utf8(raw).map_err(|_| (400, BAD_REQUEST, "invalid UTF-8 header"))?;
    let mut lines = head.split("\r\n");
    let first_line = lines.next().unwrap_or("");
    let mut parts = first_line.split(' ');
    let (method, target, version) = (
        parts.next().unwrap_or(""),
        parts.next().unwrap_or(""),
        parts.next().unwrap_or(""),
    );
    if method != "GET"
        || !target.starts_with('/')
        || (version != "HTTP/1.1" && version != "HTTP/1.0")
        || parts.next().is_some()
    {
        return Err((400, BAD_REQUEST, "invalid request line"));
    }
    let mut hosts = Vec::new();
    for line in lines.take_while(|line| !line.is_empty()) {
        let (name, value) =
            line.split_once(':')
                .ok_or((400, BAD_REQUEST, "malformed header line"))?;
        if name.eq_ignore_ascii_case("host") {
            hosts.push(value.trim());
        }
    }
    match hosts.as_slice() {
        [host] if host_is_loopback(host, rule.port) => {}
        [] => return Err((400, BAD_REQUEST, "missing Host header")),
        [_] => return Err((400, BAD_REQUEST, "Host is not this loopback listener")),
        _ => return Err((400, BAD_REQUEST, "more than one Host header")),
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if path != rule.path {
        return Err((404, "Not Found", "unknown callback path"));
    }
    if already_captured {
        return Err((410, "Gone", "OAuth callback already consumed"));
    }
    let params =
        parse_query_params(query).map_err(|_| (400, BAD_REQUEST, "duplicate query parameter"))?;
    let Some(received_state) = params.get("state") else {
        return Err((400, BAD_REQUEST, "missing OAuth state"));
    };
    if !constant_time_eq(received_state.as_bytes(), rule.expected_state.as_bytes()) {
        return Err((400, BAD_REQUEST, "invalid OAuth state"));
    }
    Ok(OAuthCallbackHit {
        path: path.to_string(),
        code: params.get("code").cloned(),
        state: received_state.clone(),
        error: params.get("error").cloned(),
        params,
    })
}

/// True for `127.0.0.1`, `localhost` or `[::1]`, with no port or this listener's port.
pub fn host_is_loopback(value: &str, port: u16) -> bool {
    let port_part = if let Some(bracketed) = value.strip_prefix('[') {
        match bracketed.split_once(']') {
            Some(("::1", rest)) => rest,
            _ => return false,
        }
    } else {
        let at = value.find(':').unwrap_or(value.len());
        let host = &value[..at];
        if host != "127.0.0.1" && !host.eq_ignore_ascii_case("localhost") {
            return false;
        }
        &value[at..]
    };
    match port_part.strip_prefix(':') {
        None => port_part.is_empty(),
        Some(digits) => {
            !digits.is_empty()
                && digits.bytes().all(|b| b.is_ascii_digit())
                && digits.parse::<u16>() == Ok(port)
        }
    }
}

/// A query key that appeared twice.
#[derive(Debug, PartialEq, Eq)]
pub struct DuplicateQueryKey(pub String);

/// Decodes `application/x-www-form-urlencoded` pairs; a key given twice refuses the query.
pub fn parse_query_params(query: &str) -> Result<BTreeMap<String, String>, DuplicateQueryKey> {
    let mut map = BTreeMap::new();
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        let (k, v) = match pair.split_once('=') {
            Some((k, v)) => (percent_decode(k), percent_decode(v)),
            None => (percent_decode(pair), String::new()),
        };
        if k.is_empty() {
            continue;
        }
        if map.contains_key(&k) {
            return Err(DuplicateQueryKey(k));
        }
        map.insert(k, v);
    }
    Ok(map)
}

fn write_http_response(
    stream: &mut TcpStream,
    deadline: Instant,
    status: u16,
    reason: &str,
    body: &str,
) {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() || stream.set_write_timeout(Some(remaining)).is_err() {
        return;
    }
    let response = format!(
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\
         Content-Length: {}\r\n\
         Cache-Control: no-store\r\n\
         X-Content-Type-Options: nosniff\r\n\
         Connection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => match (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                (Some(hi), Some(lo)) => {
                    out.push((hi << 4) | lo);
                    i += 3;
                }
                _ => {
                    out.push(b'%');
                    i += 1;
                }
            },
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}
