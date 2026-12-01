use super::*;
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    time::Duration,
};
pub struct Server {
    listener: TcpListener,
    pub origin: String,
    pub received: Vec<Value>,
}
impl Server {
    pub fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        Self {
            listener,
            origin,
            received: vec![],
        }
    }
    pub(super) fn next(&mut self) -> (String, TcpStream) {
        self.next_within(Duration::from_secs(10))
            .expect("server received no request")
    }
    pub(super) fn next_within(&mut self, timeout: Duration) -> Option<(String, TcpStream)> {
        let deadline = std::time::Instant::now() + timeout;
        let mut socket = loop {
            match self.listener.accept() {
                Ok((s, _)) => break s,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    if std::time::Instant::now() >= deadline {
                        return None;
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(e) => panic!("{e}"),
            }
        };
        socket.set_nonblocking(false).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut bytes = Vec::new();
        let mut b = [0];
        while !bytes.ends_with(b"\r\n\r\n") {
            socket.read_exact(&mut b).unwrap();
            bytes.push(b[0]);
            assert!(bytes.len() < 16384);
        }
        let text = String::from_utf8(bytes).unwrap();
        let mut words = text.lines().next().unwrap().split_whitespace();
        let method = words.next().unwrap();
        let url = words.next().unwrap();
        let headers: Vec<_> = text
            .lines()
            .skip(1)
            .filter_map(|line| line.split_once(':'))
            .map(|(n, v)| (n.to_ascii_lowercase(), v.trim().to_string()))
            .collect();
        let length: usize = headers
            .iter()
            .find(|(n, _)| n == "content-length")
            .map(|(_, v)| v.parse().unwrap())
            .unwrap_or(0);
        let mut body = vec![0; length];
        socket.read_exact(&mut body).unwrap();
        self.received.push(json!({"method":method,"url":format!("https://notes.example{url}"),"headers":headers,"body":body}));
        Some((url.into(), socket))
    }
    pub fn contacted(&self) -> bool {
        let until = std::time::Instant::now() + Duration::from_millis(300);
        loop {
            match self.listener.accept() {
                Ok((mut socket, _)) => {
                    let _ = socket.write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    );
                    return true;
                }
                Err(e)
                    if e.kind() == std::io::ErrorKind::WouldBlock
                        && std::time::Instant::now() < until =>
                {
                    std::thread::sleep(Duration::from_millis(5))
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return false,
                Err(e) => panic!("redirect probe: {e}"),
            }
        }
    }
    pub fn accept(&mut self, path: &str) -> TcpStream {
        let (url, socket) = self.next();
        assert_eq!(url, path);
        socket
    }
    pub fn pair(&mut self, a: &str, b: &str) -> [TcpStream; 2] {
        let (first, x) = self.next();
        let (second, y) = self.next();
        if first == a {
            assert_eq!(second, b);
            [x, y]
        } else {
            assert_eq!(first, b);
            assert_eq!(second, a);
            [y, x]
        }
    }
    pub fn answer(socket: &mut TcpStream, status: u16, body: &[u8]) {
        write!(
            socket,
            "HTTP/1.1 {status} Reply\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .unwrap();
        socket.write_all(body).unwrap();
    }
    pub fn reset(socket: TcpStream) {
        use std::os::fd::AsRawFd;
        let linger = libc::linger {
            l_onoff: 1,
            l_linger: 0,
        };
        assert_eq!(
            unsafe {
                libc::setsockopt(
                    socket.as_raw_fd(),
                    libc::SOL_SOCKET,
                    libc::SO_LINGER,
                    (&linger as *const libc::linger).cast(),
                    std::mem::size_of_val(&linger) as libc::socklen_t,
                )
            },
            0,
            "arm a TCP reset"
        );
        drop(socket);
    }
    pub fn aborted(socket: &mut TcpStream) {
        let mut b = [0];
        match socket.read(&mut b) {
            Ok(0) => {}
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted
                ) => {}
            other => panic!("server did not see client abort: {other:?}"),
        }
    }
}
