use std::{
    collections::BTreeMap,
    io::{Read, Write},
    net::TcpListener,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};
pub struct Server {
    pub base: String,
    pub counts: Arc<Mutex<BTreeMap<String, usize>>>,
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}
pub fn png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = vec![];
    {
        let mut encoder = png::Encoder::new(&mut bytes, width, height);
        encoder.set_color(png::ColorType::Rgb);
        let mut writer = encoder.write_header().unwrap();
        let pixels: Vec<u8> = (0..width * height)
            .flat_map(|i| {
                if i % width < width / 4 {
                    [0, 0, 255]
                } else if i % width >= width * 3 / 4 {
                    [0, 255, 0]
                } else {
                    [255, 0, 0]
                }
            })
            .collect();
        writer.write_image_data(&pixels).unwrap();
    }
    bytes
}
impl Server {
    pub fn start() -> Self {
        Self::with_drain(true)
    }
    fn with_drain(drain: bool) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let counts = Arc::new(Mutex::new(BTreeMap::<String, usize>::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (seen, stopped) = (counts.clone(), stop.clone());
        let large = Arc::new(png(4000, 2000));
        let small = Arc::new(png(40, 20));
        let origin = base.clone();
        let thread = thread::spawn(move || {
            let mut clients = vec![];
            while !stopped.load(Ordering::Relaxed) {
                let Ok((mut socket, _)) = listener.accept() else {
                    thread::sleep(Duration::from_millis(5));
                    continue;
                };
                let (seen, large, small, origin) =
                    (seen.clone(), large.clone(), small.clone(), origin.clone());
                clients.push(thread::spawn(move || {
                    // On macOS an accepted socket inherits the listener's non-blocking mode, and a
                    // read before the request arrives would end the connection.
                    socket.set_nonblocking(false).unwrap();
                    socket.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
                    let mut request = Vec::new();
                    while !request.windows(4).any(|part| part == b"\r\n\r\n") {
                        let mut chunk = [0; 4096];
                        let n = socket.read(&mut chunk).unwrap_or(0);
                        if n == 0 || request.len() + n > 16384 { return; }
                        request.extend_from_slice(&chunk[..n]);
                    }
                    let request = String::from_utf8_lossy(&request);
                    let path = request.split_whitespace().nth(1).unwrap_or("").to_string();
                    if path.is_empty() { return; }
                    *seen.lock().unwrap().entry(path.clone()).or_default() += 1;
                    thread::sleep(Duration::from_millis(if path.ends_with("/slow") { 700 } else { 200 }));
                    let rows = serde_json::to_vec(&(0..12).map(|i|serde_json::json!({"id":i,"url":format!("{origin}/{}",if i==11 {"slow"} else {"image"})})).collect::<Vec<_>>()).unwrap();
                    let body: &[u8] = if path.ends_with("/fail") { b"unavailable" } else if path.ends_with("/rows") { &rows } else if path.ends_with("/fast") { &small } else { &large };
                    let status = if path.ends_with("/fail") || path.ends_with("/status-image") { "503 Unavailable" } else { "200 OK" };
                    let content = if path.ends_with("/rows") {"application/json"}else{"image/png"};
                    let header = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nContent-Type: {content}\r\nCache-Control: max-age=60\r\nConnection: close\r\n\r\n", body.len());
                    let _ = socket.write_all(header.as_bytes()).and_then(|_| socket.write_all(body));
                    if drain {
                        let _ = socket.shutdown(std::net::Shutdown::Write);
                        let mut remaining = [0; 4096];
                        while socket.read(&mut remaining).is_ok_and(|n| n > 0) {}
                    }
                }));
            }
            for client in clients {
                client.join().unwrap();
            }
        });
        Self {
            base,
            counts,
            stop,
            thread: Some(thread),
        }
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
    }
}

fn body_response(drain: bool) -> std::io::Result<Vec<u8>> {
    use std::net::{Shutdown, TcpStream};
    let server = Server::with_drain(drain);
    let mut socket = TcpStream::connect(server.base.strip_prefix("http://").unwrap())?;
    socket.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut request = b"GET /fast HTTP/1.1\r\nHost: localhost\r\nContent-Length: 65536\r\nConnection: close\r\n\r\n".to_vec();
    request.extend(vec![b'x'; 65536]);
    socket.write_all(&request)?;
    socket.shutdown(Shutdown::Write)?;
    let mut response = vec![];
    socket.read_to_end(&mut response)?;
    assert!(response.starts_with(b"HTTP/1.1 200 OK\r\n"));
    assert_eq!(server.counts.lock().unwrap().get("/fast"), Some(&1));
    Ok(response)
}
#[test]
fn http_body_is_consumed_before_the_connection_closes() {
    body_response(true).expect("a complete request must not reset its response");
    let refused = body_response(false).unwrap_err();
    eprintln!("unread-body seed refused: {refused}");
}
#[test]
fn a_request_that_arrives_after_its_connection_is_answered() {
    use std::net::TcpStream;
    let server = Server::start();
    let mut socket = TcpStream::connect(server.base.strip_prefix("http://").unwrap()).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    // The server accepts and reads before any request byte is sent.
    thread::sleep(Duration::from_millis(200));
    socket
        .write_all(b"GET /fast HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .unwrap();
    let mut response = vec![];
    let _ = socket.read_to_end(&mut response);
    assert!(
        response.starts_with(b"HTTP/1.1 200 OK\r\n"),
        "{:?}",
        String::from_utf8_lossy(&response)
    );
}
