//! A development-only Studio server (LLP 1172.020 E10): one board over an app directory and
//! its scenarios, on loopback, serving the board's interface as it is and the canvas's pages.
//!
//! - `GET /board` answers the board; `GET /board/<pointer>` the part a JSON pointer names.
//! - `POST /<op>` is one [`Op`] by its variant's name. The body is the variant's content as
//!   the interface serializes it; a variant that carries one string may take it as the last
//!   path segment instead (`POST /select/list`), and a unit variant takes neither.
//! - An operation answers `200` with the [`Said`], or `409` with `{"refused": Refused}`.
//!   A body that is not an operation answers `400` with the reason serde gives.
//! - Every answer carries `Exact-Launches` (hosts launched) and `Exact-Ticks` (scheduler
//!   ticks), so a client can count what the board did.
//! - Any other `GET` is a file of the canvas's built site.
//!
//! The scheduler ticks on its own thread while a refresh is stale or running. Otherwise it
//! waits on a condition variable that only an operation signals, so an idle board ticks no
//! more: `Exact-Ticks` stays put.
#![forbid(unsafe_code)]
use exact_studio::api::{Bounds, Op, Said, Scenario, Studio};
use exact_studio::{Board, Copy, Launcher};
use serde_json::{json, Value};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};

const USAGE: &str = "usage: exact-studio-server --app DIR --scenarios FILE.json --site DIR \
--scratch DIR [--port 4740] [--live N] [--refreshes N]";

/// The hosts the session carries, counted as they launch.
#[derive(Default)]
struct Hosts {
    launches: AtomicUsize,
}

impl Launcher for Hosts {
    fn carries(&self, host: &str) -> bool {
        matches!(host, "engine" | "web")
    }

    fn launch(&self, host: &str, app: &Path, dir: &Path) -> Result<Copy, String> {
        self.launches.fetch_add(1, Ordering::SeqCst);
        if host == "engine" {
            return Ok(Box::new(exact_session_host_interim::Interim::launch(
                app, dir,
            )?));
        }
        let scratch = dir.parent().ok_or("a launch directory has a parent")?;
        let id = dir.file_name().ok_or("a launch directory has a name")?;
        let web = exact_session_web::Web::launch(app, scratch, &id.to_string_lossy())?;
        Ok(Box::new(web))
    }
}

struct State {
    board: Board,
    /// A refresh may be stale or running: the scheduler ticks until one tick finds neither.
    busy: bool,
    ticks: usize,
}

struct Server {
    state: Mutex<State>,
    wake: Condvar,
    hosts: Arc<Hosts>,
    site: PathBuf,
}

/// An answer: its status, content type and body.
type Answer = (u16, &'static str, Vec<u8>);

fn main() {
    if let Err(why) = run(std::env::args().skip(1).collect()) {
        eprintln!("exact-studio-server: {why}\n{USAGE}");
        std::process::exit(2);
    }
}

fn run(args: Vec<String>) -> Result<(), String> {
    let flag = |name: &str| {
        let at = args.iter().position(|a| a == name)?;
        args.get(at + 1).cloned()
    };
    let path = |name: &str| {
        flag(name)
            .map(PathBuf::from)
            .ok_or(format!("{name} is required"))
    };
    let number = |name: &str, unsaid: usize| match flag(name) {
        Some(n) => n
            .parse()
            .map_err(|_| format!("{name} takes a number, not `{n}`")),
        None => Ok(unsaid),
    };
    let (app, site, scratch) = (path("--app")?, path("--site")?, path("--scratch")?);
    let read = std::fs::read(path("--scenarios")?).map_err(|e| format!("--scenarios: {e}"))?;
    let scenarios: Vec<Scenario> =
        serde_json::from_slice(&read).map_err(|e| format!("--scenarios: {e}"))?;
    let declared = Bounds::DECLARED;
    let live = number("--live", declared.live)?;
    let bounds = Bounds {
        live,
        refreshes: number("--refreshes", declared.refreshes)?,
    };
    let port = number("--port", 4740)?;
    if !site.join("index.html").is_file() {
        return Err(format!(
            "--site {} holds no index.html: build apps/studio",
            site.display()
        ));
    }
    let hosts = Arc::new(Hosts::default());
    let mut board = Board::new(&app, &scratch, hosts.clone(), bounds);
    board
        .call(Op::Declare(scenarios))
        .map_err(|r| format!("{}: {}", r.message, r.fix))?;
    let listener = TcpListener::bind(("127.0.0.1", port as u16))
        .map_err(|e| format!("127.0.0.1:{port}: {e}; stop what holds it or pass --port"))?;
    let state = Mutex::new(State {
        board,
        busy: true,
        ticks: 0,
    });
    let server = Arc::new(Server {
        state,
        wake: Condvar::new(),
        hosts,
        site,
    });
    let ticker = server.clone();
    std::thread::spawn(move || ticker.schedule());
    println!("Exact Studio on http://127.0.0.1:{port}/");
    for stream in listener.incoming() {
        let (server, stream) = (server.clone(), stream.map_err(|e| e.to_string())?);
        std::thread::spawn(move || server.answer(stream));
    }
    Ok(())
}

impl Server {
    /// Tick while a refresh may be stale or running; otherwise sleep until an operation.
    fn schedule(&self) {
        let mut state = self.state.lock().unwrap();
        loop {
            while !state.busy {
                state = self.wake.wait(state).unwrap();
            }
            let said = state.board.call(Op::Tick { wait_ms: 25 });
            state.ticks += 1;
            state.busy = matches!(said, Ok(Said::Ticked { started, finished, running })
                if running > 0 || !started.is_empty() || !finished.is_empty());
            drop(state);
            std::thread::yield_now();
            state = self.state.lock().unwrap();
        }
    }

    fn answer(&self, mut stream: TcpStream) {
        let (status, kind, body) = match self.read(&mut stream) {
            Ok((method, path, body)) => self.route(&method, &path, &body),
            Err(e) => (400, "text/plain", e.to_string().into_bytes()),
        };
        let launches = self.hosts.launches.load(Ordering::SeqCst);
        let ticks = self.state.lock().unwrap().ticks;
        let head = format!(
            "HTTP/1.1 {status} {}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\
             Cache-Control: no-store\r\nExact-Launches: {launches}\r\nExact-Ticks: {ticks}\r\n\
             Connection: close\r\n\r\n",
            reason(status),
            body.len()
        );
        let _ = stream
            .write_all(head.as_bytes())
            .and_then(|_| stream.write_all(&body));
    }

    /// A request's method, path without its query, and body.
    fn read(&self, stream: &mut TcpStream) -> io::Result<(String, String, Vec<u8>)> {
        let mut reader = BufReader::new(stream.try_clone()?);
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let mut words = line.split_whitespace();
        let method = words.next().unwrap_or_default().to_string();
        let path = words
            .next()
            .unwrap_or("/")
            .split('?')
            .next()
            .unwrap_or("/")
            .to_string();
        let mut length = 0;
        loop {
            let mut header = String::new();
            reader.read_line(&mut header)?;
            match header.trim_end().split_once(':') {
                Some((k, v)) if k.eq_ignore_ascii_case("content-length") => {
                    length = v.trim().parse().map_err(io::Error::other)?
                }
                Some(_) => {}
                None => break,
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body)?;
        Ok((method, path, body))
    }

    fn route(&self, method: &str, path: &str, body: &[u8]) -> Answer {
        match (method, path.strip_prefix("/board")) {
            ("POST", _) => self.operate(path, body),
            ("GET", Some(pointer)) if pointer.is_empty() || pointer.starts_with('/') => {
                let said = self.state.lock().unwrap().board.call(Op::Read);
                let Ok(Said::Board(board)) = said else {
                    unreachable!("a read answers the board")
                };
                let board = serde_json::to_value(board).expect("a board serializes");
                match board.pointer(pointer) {
                    Some(part) => (200, "application/json", part.to_string().into_bytes()),
                    None => (
                        404,
                        "text/plain",
                        format!("the board has no `{pointer}`").into(),
                    ),
                }
            }
            ("GET", _) => self.file(path),
            _ => (
                405,
                "text/plain",
                b"GET a file or the board; POST an operation".to_vec(),
            ),
        }
    }

    /// One operation, by its variant's name, as the interface deserializes it.
    fn operate(&self, path: &str, body: &[u8]) -> Answer {
        let (variant, segment) = match path[1..].split_once('/') {
            Some((variant, segment)) => (variant, Some(decode(segment))),
            None => (&path[1..], None),
        };
        let content = match (body.is_empty(), segment) {
            (false, _) => match serde_json::from_slice(body) {
                Ok(content) => Some(content),
                Err(e) => return (400, "text/plain", format!("the body: {e}").into_bytes()),
            },
            (true, segment) => segment.map(Value::String),
        };
        let op = match content {
            Some(content) => json!({ variant: content }),
            None => Value::String(variant.into()),
        };
        let op: Op = match serde_json::from_value(op) {
            Ok(op) => op,
            Err(e) => return (400, "text/plain", format!("`{variant}`: {e}").into_bytes()),
        };
        let mut state = self.state.lock().unwrap();
        let said = state.board.call(op);
        state.busy = true;
        self.wake.notify_one();
        let (status, said) = match said {
            Ok(said) => (200, serde_json::to_vec(&said)),
            Err(refused) => (409, serde_json::to_vec(&json!({ "refused": refused }))),
        };
        (
            status,
            "application/json",
            said.expect("an answer serializes"),
        )
    }

    fn file(&self, path: &str) -> Answer {
        let relative = path.trim_start_matches('/');
        let mut file = self.site.join(relative);
        if file.is_dir() {
            file = file.join("index.html");
        }
        let kind = match file.extension().and_then(|e| e.to_str()) {
            Some("html") => "text/html; charset=utf-8",
            Some("json") => "application/json",
            _ => "application/octet-stream",
        };
        match std::fs::read(&file) {
            Ok(bytes) if !relative.split('/').any(|s| s == "..") => (200, kind, bytes),
            _ => {
                let missing = std::fs::read(self.site.join("404.html")).unwrap_or_default();
                (404, "text/html; charset=utf-8", missing)
            }
        }
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        404 => "Not Found",
        405 => "Method Not Allowed",
        _ => "Conflict",
    }
}

/// A path segment with its `%XX` escapes decoded.
fn decode(segment: &str) -> String {
    let (bytes, mut out, mut at) = (segment.as_bytes(), vec![], 0);
    while at < bytes.len() {
        let hex = segment
            .get(at + 1..at + 3)
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match (bytes[at], hex) {
            (b'%', Some(byte)) => (out.push(byte), at += 3),
            (byte, _) => (out.push(byte), at += 1),
        };
    }
    String::from_utf8_lossy(&out).into_owned()
}
