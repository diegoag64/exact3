use crate::*;
use std::io::{Read, Write};
use std::net::TcpStream;

#[test]
fn loopback_http_and_rfc6455_websocket_handshake_work_and_destroy_cleans_up() {
    schema().validate().unwrap();
    // RFC 6455 §1.3 official vector.
    assert_eq!(
        websocket_accept_key("dGhlIHNhbXBsZSBub25jZQ=="),
        "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
    );

    let mut srv = LocalServerSession::default();
    let (id, addr) = srv.bind_loopback("127.0.0.1", 0).unwrap();
    assert!(addr.ip().is_loopback());

    let client = std::thread::spawn(move || {
        let mut s = TcpStream::connect(addr).unwrap();
        s.write_all(b"GET /cb?code=abc&state=xyz HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .unwrap();
        let mut resp = String::new();
        s.read_to_string(&mut resp).unwrap();
        resp
    });
    let req = srv
        .serve_one_http(id, |_| (200, vec![], b"callback-ok".to_vec()))
        .unwrap();
    assert_eq!(req.method, "GET");
    assert_eq!(req.target, "/cb?code=abc&state=xyz");
    let resp = client.join().unwrap();
    assert!(resp.contains("200 OK") && resp.ends_with("callback-ok"));

    srv.destroy();
    assert_eq!(srv.active_listener_count(), 0);
    assert_eq!(
        srv.bind_loopback("127.0.0.1", 0).unwrap_err(),
        LocalServerError::Destroyed
    );
}

#[cfg(unix)]
#[test]
fn unix_domain_socket_sets_0600_and_destroy_removes_socket_file() {
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixStream;

    let path = std::env::temp_dir().join(format!("exact-ls-{}.sock", std::process::id()));
    let mut srv = LocalServerSession::default();
    let id = srv.bind_unix_socket(&path).unwrap();
    let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);

    let p2 = path.clone();
    let client = std::thread::spawn(move || {
        let mut s = UnixStream::connect(&p2).unwrap();
        s.write_all(b"ping").unwrap();
        let mut buf = [0u8; 16];
        let n = s.read(&mut buf).unwrap();
        String::from_utf8_lossy(&buf[..n]).into_owned()
    });
    let received = srv.accept_one_unix_line(id, b"pong").unwrap();
    assert_eq!(received, "ping");
    assert_eq!(client.join().unwrap(), "pong");

    srv.destroy();
    assert!(!path.exists());
}

#[test]
fn seeded_non_loopback_bind_and_bad_pipe_names_are_refused() {
    let mut srv = LocalServerSession::default();
    assert!(matches!(
        srv.bind_loopback("0.0.0.0", 0),
        Err(LocalServerError::NonLoopbackRefused(_))
    ));
    assert!(matches!(
        srv.bind_loopback("203.0.113.5", 0),
        Err(LocalServerError::NonLoopbackRefused(_))
    ));
    assert!(validate_windows_pipe_name(r"\\.\pipe\exact-auth-1").is_ok());
    assert!(validate_windows_pipe_name(r"\\.\pipe\other").is_err());
    assert!(validate_windows_pipe_name(r"\\.\pipe\exact-..\escape").is_err());
}
