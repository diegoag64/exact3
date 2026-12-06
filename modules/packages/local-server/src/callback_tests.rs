//! The OAuth callback server: one absolute deadline per connection, prompt shutdown
//! while a client trickles, the Host and duplicate-key refusals, and the accept loop's
//! cost law (W10). Shutdown with no descriptor left is `tests/no_descriptor_left.rs`.
use crate::callback::{
    host_is_loopback, parse_query_params, read_request_head, DuplicateQueryKey,
    LoopbackOAuthServer, ReadHeadError, CONNECTION_DEADLINE,
};
use std::collections::BTreeMap;
use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// Sends one byte every 100 ms until a write fails or `limit` passes.
fn trickle(addr: SocketAddr, limit: Duration) -> JoinHandle<()> {
    thread::spawn(move || {
        let Ok(mut stream) = TcpStream::connect(addr) else {
            return;
        };
        let started = Instant::now();
        let bytes = b"GET /cb?state=n HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Pad: ";
        let mut i = 0;
        while started.elapsed() < limit {
            if stream.write_all(&[bytes[i % bytes.len()]]).is_err() {
                return;
            }
            i += 1;
            thread::sleep(Duration::from_millis(100));
        }
    })
}

fn exchange(addr: SocketAddr, request: &str) -> String {
    let mut stream = TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    let mut response = String::new();
    let _ = stream.read_to_string(&mut response);
    response
}

fn status(response: &str) -> u16 {
    response
        .split(' ')
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or(0)
}

type HeadReader = fn(&mut TcpStream, Instant, &AtomicBool) -> Result<Vec<u8>, ReadHeadError>;

/// The deadline check: a reader given a 600 ms deadline gives up on a trickling client
/// within the deadline plus 300 ms, timed out.
fn trickle_is_cut_by(reader: HeadReader) -> Result<Duration, String> {
    let deadline = Duration::from_millis(600);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let client = trickle(listener.local_addr().unwrap(), Duration::from_millis(2_500));
    let (mut stream, _) = listener.accept().unwrap();
    let started = Instant::now();
    let outcome = reader(&mut stream, started + deadline, &AtomicBool::new(false));
    let took = started.elapsed();
    drop(stream);
    client.join().unwrap();
    if took > deadline + Duration::from_millis(300) {
        return Err(format!(
            "a trickling client held the reader {took:?} ({outcome:?})"
        ));
    }
    if outcome != Err(ReadHeadError::TimedOut) {
        return Err(format!("reader returned {outcome:?} after {took:?}"));
    }
    Ok(took)
}

#[test]
fn a_trickling_client_is_cut_at_one_absolute_deadline() {
    let took = trickle_is_cut_by(read_request_head).unwrap();
    assert!(took >= Duration::from_millis(550), "cut early: {took:?}");
}

/// Seed: the earlier reader set a fresh timeout before each read, so each byte extended it.
fn per_read_timeout_reader(
    stream: &mut TcpStream,
    deadline: Instant,
    _shutdown: &AtomicBool,
) -> Result<Vec<u8>, ReadHeadError> {
    let per_read = deadline.saturating_duration_since(Instant::now());
    stream.set_read_timeout(Some(per_read)).unwrap();
    let mut buf = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        match stream.read(&mut byte) {
            Ok(0) => return Err(ReadHeadError::Malformed),
            Ok(_) => {
                buf.push(byte[0]);
                if buf.ends_with(b"\r\n\r\n") {
                    return Ok(buf);
                }
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                return Err(ReadHeadError::TimedOut)
            }
            Err(_) => return Err(ReadHeadError::Malformed),
        }
    }
}

#[test]
fn seeded_per_read_timeout_lets_a_trickling_client_hold_the_reader() {
    let err = trickle_is_cut_by(per_read_timeout_reader).unwrap_err();
    println!("refused: {err}");
    assert!(err.contains("held the reader"), "{err}");
}

#[test]
fn the_server_answers_a_trickling_client_408_at_its_deadline_and_serves_the_next() {
    let mut srv = LoopbackOAuthServer::bind("127.0.0.1", 0, "/cb", "n").unwrap();
    let addr = srv.local_addr();
    let started = Instant::now();
    let slow = TcpStream::connect(addr).unwrap();
    let mut writer = slow.try_clone().unwrap();
    // Trickles past the deadline; the response is read on this thread as it arrives.
    let trickler = thread::spawn(move || {
        let limit = CONNECTION_DEADLINE + Duration::from_millis(800);
        let begun = Instant::now();
        while begun.elapsed() < limit && writer.write_all(b"x").is_ok() {
            thread::sleep(Duration::from_millis(100));
        }
    });
    let mut reader = slow;
    reader
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut answered = Vec::new();
    let mut buf = [0u8; 512];
    while let Ok(n @ 1..) = reader.read(&mut buf) {
        answered.extend_from_slice(&buf[..n]);
    }
    let took = started.elapsed();
    trickler.join().unwrap();
    let answered = String::from_utf8_lossy(&answered);
    assert_eq!(status(&answered), 408, "{answered}");
    assert!(
        took < CONNECTION_DEADLINE + Duration::from_millis(500),
        "{took:?}"
    );
    let next = exchange(addr, "GET /cb?state=n HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n");
    assert_eq!(status(&next), 200, "{next}");
    srv.shutdown();
}

/// The shutdown check: with a reader blocked on a connected, silent client, stopping
/// returns within 150 ms. `interrupt` is what `shutdown()` does to the stream.
fn stop_latency(interrupt: bool) -> Result<Duration, String> {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let client = thread::spawn(move || {
        let _silent = TcpStream::connect(addr).unwrap();
        thread::sleep(Duration::from_millis(1_500));
    });
    let (stream, _) = listener.accept().unwrap();
    let handle = stream.try_clone().unwrap();
    let shutdown = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&shutdown);
    let reader = thread::spawn(move || {
        let mut stream = stream;
        let deadline = Instant::now() + Duration::from_millis(1_000);
        read_request_head(&mut stream, deadline, &flag)
    });
    thread::sleep(Duration::from_millis(150));
    let started = Instant::now();
    shutdown.store(true, Ordering::SeqCst);
    if interrupt {
        handle.shutdown(Shutdown::Both).unwrap();
    }
    let outcome = reader.join().unwrap();
    let took = started.elapsed();
    drop(handle);
    client.join().unwrap();
    if outcome != Err(ReadHeadError::Shutdown) || took > Duration::from_millis(150) {
        return Err(format!("stopping took {took:?} and gave {outcome:?}"));
    }
    Ok(took)
}

#[test]
fn shutdown_interrupts_the_connection_being_served() {
    stop_latency(true).unwrap();
}

/// Seed: a shutdown that only raises the flag waits out the connection's deadline.
#[test]
fn seeded_shutdown_without_interrupt_waits_for_the_deadline() {
    let err = stop_latency(false).unwrap_err();
    println!("refused: {err}");
    assert!(err.contains("stopping took"), "{err}");
}

#[test]
fn destroy_returns_promptly_while_a_client_trickles() {
    let mut srv = LoopbackOAuthServer::bind("127.0.0.1", 0, "/cb", "n").unwrap();
    let client = trickle(srv.local_addr(), Duration::from_millis(1_500));
    thread::sleep(Duration::from_millis(250));
    let started = Instant::now();
    srv.shutdown();
    let took = started.elapsed();
    client.join().unwrap();
    assert!(took < Duration::from_millis(500), "shutdown took {took:?}");
}

type HostRule = fn(&str, u16) -> bool;

/// The Host check: exactly the loopback names, with no port or this listener's.
fn host_rule_holds(rule: HostRule) -> Result<(), String> {
    let port = 8123;
    let accepted = [
        "127.0.0.1",
        "127.0.0.1:8123",
        "localhost:8123",
        "LOCALHOST",
        "[::1]",
        "[::1]:8123",
    ];
    let refused = [
        "",
        "evil.example",
        "evil.example:8123",
        "127.0.0.1:1",
        "127.0.0.1.evil.example",
        "localhost.evil.example:8123",
        "127.0.0.2:8123",
        "[::2]:8123",
        "[::1",
        "127.0.0.1:+8123",
        "127.0.0.1:",
    ];
    let wrong: Vec<String> = accepted
        .iter()
        .filter(|h| !rule(h, port))
        .map(|h| format!("refused {h:?}"))
        .chain(
            refused
                .iter()
                .filter(|h| rule(h, port))
                .map(|h| format!("accepted {h:?}")),
        )
        .collect();
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(wrong.join(", "))
    }
}

#[test]
fn the_host_header_must_name_this_loopback_listener() {
    host_rule_holds(host_is_loopback).unwrap();
    let mut srv = LoopbackOAuthServer::bind("127.0.0.1", 0, "/cb", "n").unwrap();
    let addr = srv.local_addr();
    let port = addr.port();
    for (request, expected) in [
        ("GET /cb?state=n HTTP/1.1\r\n\r\n".to_string(), 400),
        (
            "GET /cb?state=n HTTP/1.1\r\nHost: evil.example\r\n\r\n".to_string(),
            400,
        ),
        (
            "GET /cb?state=n HTTP/1.1\r\nHost: 127.0.0.1\r\nHost: evil.example\r\n\r\n".to_string(),
            400,
        ),
        (
            format!(
                "GET /cb?state=n HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n\r\n",
                port ^ 1
            ),
            400,
        ),
        (
            format!("GET /cb?state=n HTTP/1.1\r\nhost: localhost:{port}\r\n\r\n"),
            200,
        ),
    ] {
        let response = exchange(addr, &request);
        assert_eq!(status(&response), expected, "{request:?} -> {response}");
    }
    srv.shutdown();
}

/// Seed: the earlier server read no Host header at all.
#[test]
fn seeded_any_host_accepted_fails_the_host_check() {
    let err = host_rule_holds(|_, _| true).unwrap_err();
    println!("refused: {err}");
    assert!(err.contains("accepted \"evil.example\""), "{err}");
}

type QueryParser = fn(&str) -> Result<BTreeMap<String, String>, DuplicateQueryKey>;

/// The duplicate-key check: a key given twice, however encoded, refuses the query.
fn duplicates_refused(parse: QueryParser) -> Result<(), String> {
    let mut wrong = Vec::new();
    for query in [
        "state=bad&state=good",
        "code=a&code=b&state=n",
        "state=x&st%61te=y",
    ] {
        if parse(query).is_ok() {
            wrong.push(format!("accepted {query:?}"));
        }
    }
    match parse("code=a%20b&state=n") {
        Ok(map) if map["code"] == "a b" && map["state"] == "n" => {}
        other => wrong.push(format!("a plain query gave {other:?}")),
    }
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(wrong.join(", "))
    }
}

#[test]
fn duplicate_query_keys_are_refused_400() {
    duplicates_refused(parse_query_params).unwrap();
    let mut srv = LoopbackOAuthServer::bind("127.0.0.1", 0, "/cb", "good").unwrap();
    let addr = srv.local_addr();
    for query in ["state=bad&state=good", "code=a&code=b&state=good"] {
        let response = exchange(
            addr,
            &format!("GET /cb?{query} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"),
        );
        assert_eq!(status(&response), 400, "{query}: {response}");
        assert!(
            response.ends_with("duplicate query parameter"),
            "{response}"
        );
    }
    let response = exchange(
        addr,
        "GET /cb?code=c&state=good HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
    );
    assert_eq!(status(&response), 200, "{response}");
    let hit = srv.await_callback(Duration::from_secs(2)).unwrap();
    assert_eq!(hit.code.as_deref(), Some("c"));
    srv.shutdown();
}

/// Seed: the earlier parser kept the last value of a repeated key.
#[test]
fn seeded_last_value_wins_fails_the_duplicate_check() {
    let last_wins: QueryParser = |query| {
        Ok(query
            .split('&')
            .filter_map(|pair| pair.split_once('='))
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect())
    };
    let err = duplicates_refused(last_wins).unwrap_err();
    println!("refused: {err}");
    assert!(err.contains("accepted \"state=bad&state=good\""), "{err}");
}

/// An accept loop whose work the cost law counts.
trait CountedAccept {
    fn addr(&self) -> SocketAddr;
    fn wakeups(&self) -> u64;
    fn stop(&mut self);
}

impl CountedAccept for LoopbackOAuthServer {
    fn addr(&self) -> SocketAddr {
        self.local_addr()
    }
    fn wakeups(&self) -> u64 {
        self.accept_wakeups()
    }
    fn stop(&mut self) {
        self.shutdown();
    }
}

/// The accept loop's cost law (W10): over an idle window it wakes 0 times, and serving
/// `n` connections wakes it exactly `n` times, at n = 2 and n = 16. Returns
/// `(n, wakeups, wall)` per size; time is recorded beside the counts.
fn accept_cost_law<S: CountedAccept>(
    start: impl Fn() -> S,
) -> Result<Vec<(u64, u64, Duration)>, String> {
    let mut readings = Vec::new();
    for n in [2u64, 16] {
        let mut server = start();
        thread::sleep(Duration::from_millis(120));
        let idle = server.wakeups();
        let started = Instant::now();
        for _ in 0..n {
            let response = exchange(
                server.addr(),
                "GET /elsewhere HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
            );
            if status(&response) != 404 {
                server.stop();
                return Err(format!("unexpected response {response:?}"));
            }
        }
        let wall = started.elapsed();
        let woke = server.wakeups();
        server.stop();
        let after = server.wakeups();
        if idle != 0 {
            return Err(format!("{idle} wakeups while idle at n = {n}"));
        }
        if woke != n {
            return Err(format!("{woke} wakeups for {n} connections"));
        }
        if after != woke {
            return Err(format!("stopping woke accept {} time(s)", after - woke));
        }
        readings.push((n, woke, wall));
    }
    Ok(readings)
}

#[test]
fn the_accept_loop_wakes_once_per_connection_and_never_while_idle() {
    let readings =
        accept_cost_law(|| LoopbackOAuthServer::bind("127.0.0.1", 0, "/cb", "n").unwrap()).unwrap();
    println!("accept cost law (n, wakeups, wall): {readings:?}");
}

/// Seed: the earlier loop polled a non-blocking listener every 5 ms.
struct PollingAccept {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    wakeups: Arc<AtomicU64>,
    worker: Option<JoinHandle<()>>,
}

impl PollingAccept {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let wakeups = Arc::new(AtomicU64::new(0));
        let (worker_stop, worker_wakeups) = (Arc::clone(&stop), Arc::clone(&wakeups));
        let worker = thread::spawn(move || {
            while !worker_stop.load(Ordering::SeqCst) {
                let accepted = listener.accept();
                worker_wakeups.fetch_add(1, Ordering::Relaxed);
                match accepted {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let mut buf = [0u8; 1024];
                        let _ = stream.read(&mut buf);
                        let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    }
                    Err(_) => thread::sleep(Duration::from_millis(5)),
                }
            }
        });
        Self {
            addr,
            stop,
            wakeups,
            worker: Some(worker),
        }
    }
}

impl CountedAccept for PollingAccept {
    fn addr(&self) -> SocketAddr {
        self.addr
    }
    fn wakeups(&self) -> u64 {
        self.wakeups.load(Ordering::Relaxed)
    }
    fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(worker) = self.worker.take() {
            worker.join().unwrap();
        }
    }
}

#[test]
fn seeded_polling_accept_loop_fails_the_cost_law() {
    let err = accept_cost_law(PollingAccept::start).unwrap_err();
    println!("refused: {err}");
    assert!(err.contains("wakeups while idle"), "{err}");
}
