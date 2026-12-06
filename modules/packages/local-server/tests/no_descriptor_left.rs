//! `LoopbackOAuthServer::shutdown` wakes an idle accept loop and joins when the process
//! has no descriptor left: each test runs itself again in a child process limited to
//! 256 descriptors, takes them all, and stops a server there.
//!
//! These tests spawn processes, so they live in their own test binary: while a spawn
//! copies a process's descriptors, a listener another test of that process has just
//! closed can still accept a connection.
#![cfg(unix)]
#![forbid(unsafe_code)]

use exact_pkg_local_server::callback::LoopbackOAuthServer;
use exact_pkg_local_server::wake::{self, Ready, WakeSender};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// Set in the child process a test starts of itself.
const EXHAUSTED_CHILD: &str = "EXACT_LOCAL_SERVER_EXHAUSTED_CHILD";
/// How long the child may take to stop its server once no descriptor is left.
const EXHAUSTED_STOP_LIMIT: Duration = Duration::from_secs(4);

/// A server the check stops.
trait Stoppable {
    fn addr(&self) -> SocketAddr;
    fn stop(&mut self);
}

impl Stoppable for LoopbackOAuthServer {
    fn addr(&self) -> SocketAddr {
        self.local_addr()
    }
    fn stop(&mut self) {
        self.shutdown();
    }
}

/// In the child: leaves the process no descriptor, then stops an idle server.
fn exhaust_and_stop(mut server: impl Stoppable) {
    thread::sleep(Duration::from_millis(50));
    let mut held = Vec::new();
    while let Ok(file) = std::fs::File::open("/dev/null") {
        held.push(file);
        assert!(
            held.len() < 1_000_000,
            "the descriptor limit was never reached"
        );
    }
    let refused = TcpStream::connect(server.addr()).is_err();
    let started = Instant::now();
    server.stop();
    let stopped = started.elapsed();
    drop(held);
    assert!(refused, "a socket could still be opened");
    println!("stopped in {stopped:?} with no descriptor left");
}

/// Runs `test` again in a child process with `EXHAUSTED_CHILD` set and at most 256
/// descriptors, so filling them is quick; its output, or why it failed, once it exits
/// or is killed at `EXHAUSTED_STOP_LIMIT`.
fn exhausted_child(test: &str) -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut child = Command::new("/bin/sh")
        .args(["-c", "ulimit -n 256 && exec \"$0\" \"$@\""])
        .arg(exe)
        .args([test, "--exact", "--nocapture", "--test-threads=1"])
        .env(EXHAUSTED_CHILD, "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let deadline = Instant::now() + EXHAUSTED_STOP_LIMIT;
    loop {
        if child.try_wait().map_err(|e| e.to_string())?.is_some() {
            break;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!(
                "still running after {EXHAUSTED_STOP_LIMIT:?}; killed"
            ));
        }
        thread::sleep(Duration::from_millis(20));
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    if !out.status.success() {
        return Err(format!(
            "child failed: {text}{}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(text)
}

#[test]
fn idle_shutdown_returns_with_no_descriptor_left() {
    if std::env::var_os(EXHAUSTED_CHILD).is_some() {
        let server = LoopbackOAuthServer::bind("127.0.0.1", 0, "/cb", "n").unwrap();
        return exhaust_and_stop(server);
    }
    let out = exhausted_child("idle_shutdown_returns_with_no_descriptor_left").unwrap();
    let line = out.lines().find(|l| l.contains("stopped in"));
    assert!(line.is_some(), "{out}");
    println!("{}", line.unwrap());
}

/// A worker woken through the loopback TCP pair made at bind, the mechanism the server
/// uses on Windows: the same wait and wake, here with `poll` in place of `WSAPoll`.
struct TcpPairWorker {
    addr: SocketAddr,
    wake: Option<WakeSender<TcpStream>>,
    worker: Option<JoinHandle<()>>,
}

impl TcpPairWorker {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (wake, waiter) = wake::tcp_pair(&listener).unwrap();
        let worker = thread::spawn(move || loop {
            match waiter.wait(&listener) {
                Ok(Ready::Woken) => break,
                Ok(Ready::Listener) => drop(listener.accept()),
                Err(_) => thread::sleep(Duration::from_millis(50)),
            }
        });
        Self {
            addr,
            wake: Some(wake),
            worker: Some(worker),
        }
    }
}

impl Stoppable for TcpPairWorker {
    fn addr(&self) -> SocketAddr {
        self.addr
    }
    fn stop(&mut self) {
        if let Some(wake) = self.wake.take() {
            wake.wake();
        }
        if let Some(worker) = self.worker.take() {
            worker.join().unwrap();
        }
    }
}

#[test]
fn a_tcp_pair_wake_stops_with_no_descriptor_left() {
    if std::env::var_os(EXHAUSTED_CHILD).is_some() {
        return exhaust_and_stop(TcpPairWorker::start());
    }
    let out = exhausted_child("a_tcp_pair_wake_stops_with_no_descriptor_left").unwrap();
    let line = out.lines().find(|l| l.contains("stopped in"));
    assert!(line.is_some(), "{out}");
    println!("{}", line.unwrap());
}

/// Seed: the earlier shutdown (and, until this change, the non-Unix one) woke a blocked
/// `accept` by connecting to the listener.
struct ConnectingWake {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl ConnectingWake {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&stop);
        let worker = thread::spawn(move || {
            while !worker_stop.load(Ordering::SeqCst) {
                let _ = listener.accept();
            }
        });
        Self {
            addr,
            stop,
            worker: Some(worker),
        }
    }
}

impl Stoppable for ConnectingWake {
    fn addr(&self) -> SocketAddr {
        self.addr
    }
    fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect_timeout(&self.addr, Duration::from_millis(500));
        if let Some(worker) = self.worker.take() {
            worker.join().unwrap();
        }
    }
}

#[test]
fn seeded_connecting_wake_hangs_with_no_descriptor_left() {
    if std::env::var_os(EXHAUSTED_CHILD).is_some() {
        return exhaust_and_stop(ConnectingWake::start());
    }
    let err = exhausted_child("seeded_connecting_wake_hangs_with_no_descriptor_left").unwrap_err();
    println!("refused: {err}");
    assert!(err.contains("still running after"), "{err}");
}
