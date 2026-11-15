#[cfg(test)]
fn stalled_peer(
    secure: bool,
    flood_pongs: bool,
) -> (
    TcpSocketTransport,
    String,
    Sender<()>,
    Arc<PumpObserver>,
    std::thread::JoinHandle<()>,
) {
    let listener = slow_peer_listener();
    let port = listener.local_addr().unwrap().port();
    let (release_peer, released) = channel();
    let observer = Arc::new(PumpObserver::default());
    let (transport, server) = if secure {
        let (_, client, server) = local_tls();
        (
            TcpSocketTransport::with_tls_and_pump_observer(client, Arc::clone(&observer)),
            Some(server),
        )
    } else {
        (
            TcpSocketTransport::with_pump_observer(Arc::clone(&observer)),
            None,
        )
    };
    let peer = std::thread::spawn(move || {
        let tcp = listener.accept().unwrap().0;
        tcp.set_write_timeout(Some(Duration::from_secs(3))).unwrap();
        let hold = |wire: &mut (dyn ReadWrite + '_)| {
            server_handshake(wire);
            if flood_pongs {
                let pong = frame(true, 0xA, &[7; 125]);
                while wire.write_all(&pong).is_ok() {}
            } else {
                // After the handshake, neither read nor write until the
                // client's own no-progress deadline has failed the socket.
                let _ = released.recv_timeout(Duration::from_secs(5));
            }
        };
        if let Some(server) = server {
            let connection = rustls::ServerConnection::new(server).unwrap();
            let mut wire = rustls::StreamOwned::new(connection, tcp);
            hold(&mut wire);
        } else {
            let mut wire = tcp;
            hold(&mut wire);
        }
    });

    let scheme = if secure { "wss" } else { "ws" };
    (
        transport,
        format!("{scheme}://localhost:{port}/stall"),
        release_peer,
        observer,
        peer,
    )
}

#[cfg(test)]
trait ReadWrite: Read + Write {}
#[cfg(test)]
impl<T: Read + Write> ReadWrite for T {}

#[cfg(test)]
fn assert_stall_deadline(secure: bool, flood_pongs: bool) {
    let (transport, url, release_peer, observer, peer) = stalled_peer(secure, flood_pongs);
    let mut socket = transport
        .connect(
            &url::Url::parse(&url).unwrap(),
            1024,
            &AbortSignal::default(),
        )
        .unwrap();
    let sender = socket.sender().expect("the portable socket has a sender");
    socket.send_binary(&vec![5u8; LARGE_SEND]).unwrap();
    if !flood_pongs {
        wait_for_kernel_backpressure(&observer);
        assert_eq!(
            sender.buffered_messages(),
            1,
            "the active portable message remains counted until it reaches the network"
        );
    }
    let error = socket
        .next()
        .expect_err("the client's no-progress deadline must fail the socket");
    assert!(
        error
            .to_string()
            .contains("the socket write made no progress before its deadline"),
        "unexpected stalled-write failure: {error}"
    );
    assert!(
        observer.network_bytes.load(Ordering::Acquire) > 0,
        "the test must partially write the frame before it stalls"
    );
    let last_progress = observer
        .last_write_progress
        .lock()
        .expect("WebSocket progress observer poisoned")
        .expect("a partial write records its progress instant");
    let stalled_for = last_progress.elapsed();
    assert!(
        stalled_for >= WRITE_STALL_TIMEOUT && stalled_for < Duration::from_secs(3),
        "the {:?} write made no progress for {stalled_for:?}, expected at least {WRITE_STALL_TIMEOUT:?}",
        if secure { "TLS" } else { "plaintext" }
    );
    eprintln!(
        "{} stalled write failed after {stalled_for:?} without progress, with {} network bytes written{}",
        if secure { "TLS" } else { "plaintext" },
        observer.network_bytes.load(Ordering::Acquire),
        if flood_pongs {
            " during a pong flood"
        } else {
            ""
        }
    );
    let _ = release_peer.send(());
    drop(socket);
    peer.join().unwrap();
}

#[test]
fn silent_peer_stalls_plaintext_and_partial_tls_writes_at_the_deadline() {
    assert_stall_deadline(false, false);
    assert_stall_deadline(true, false);
}

#[test]
fn pong_flood_cannot_starve_the_stalled_write_deadline() {
    assert_stall_deadline(false, true);
}

const LOCAL_CERT: &str = "MIIBcDCCARagAwIBAgIJAL/L9Qemvq28MAoGCCqGSM49BAMCMBQxEjAQBgNVBAMMCWxvY2FsaG9zdDAeFw0yNjEwMDQxMzQ2MTBaFw0yNzEwMDQxMzQ2MTBaMBQxEjAQBgNVBAMMCWxvY2FsaG9zdDBZMBMGByqGSM49AgEGCCqGSM49AwEHA0IABB+9b/H/REalNbaY5CeIowEsLfdmeVL8M/iQgCo4BrJM+IgYXRIUDI6EdvgZkkyBFTr8dIRFr/5u/AX/0vRU3p2jUTBPMBoGA1UdEQQTMBGCCWxvY2FsaG9zdIcEfwAAATAMBgNVHRMBAf8EAjAAMA4GA1UdDwEB/wQEAwIHgDATBgNVHSUEDDAKBggrBgEFBQcDATAKBggqhkjOPQQDAgNIADBFAiBU7Mu0QDVetJW9tm7u7aoPrVQcEqkO0IUkZ0aMgPA6GwIhAPMuBqpj21v+kfb7/bCjL94nmzgQkNzpdDPei6+PzVpa";
const LOCAL_KEY: &str = "MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgNuGe4B07FBTDauLEJyJRWafyt3Hlvuh33z/wS96uBu2hRANCAAQfvW/x/0RGpTW2mOQniKMBLC33ZnlS/DP4kIAqOAayTPiIGF0SFAyOhHb4GZJMgRU6/HSERa/+bvwF/9L0VN6d";

fn local_tls() -> (
    Vec<u8>,
    Arc<rustls::ClientConfig>,
    Arc<rustls::ServerConfig>,
) {
    use base64::Engine as _;
    let cert_bytes = base64::engine::general_purpose::STANDARD
        .decode(LOCAL_CERT)
        .unwrap();
    let cert = rustls::pki_types::CertificateDer::from(cert_bytes.clone());
    let key = rustls::pki_types::PrivateKeyDer::Pkcs8(rustls::pki_types::PrivatePkcs8KeyDer::from(
        base64::engine::general_purpose::STANDARD
            .decode(LOCAL_KEY)
            .unwrap(),
    ));
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut roots = rustls::RootCertStore::empty();
    roots.add(cert.clone()).unwrap();
    let client = rustls::ClientConfig::builder_with_provider(Arc::clone(&provider))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let server = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![cert], key)
        .unwrap();
    (cert_bytes, Arc::new(client), Arc::new(server))
}

#[test]
fn zero_from_write_tls_is_an_abnormal_close() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (_, client, server) = local_tls();
    let peer = std::thread::spawn(move || {
        let tcp = listener.accept().unwrap().0;
        tcp.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let connection = rustls::ServerConnection::new(server).unwrap();
        let mut wire = rustls::StreamOwned::new(connection, tcp);
        server_handshake(&mut wire);
        let mut byte = [0; 1];
        let _ = wire.read(&mut byte);
    });

    let transport = TcpSocketTransport::with_tls_zero_socket_writes(client);
    let url = url::Url::parse(&format!("wss://localhost:{port}/zero-write")).unwrap();
    let mut socket = transport
        .connect(&url, 1024, &AbortSignal::default())
        .unwrap();
    socket.send_text("drive rustls through the pump").unwrap();
    assert_eq!(
        socket.next().unwrap(),
        Incoming::Closed {
            code: 1006,
            reason: String::new(),
        }
    );
    drop(socket);
    peer.join().unwrap();
}

pub(crate) fn tls_echo_peer() -> (
    u16,
    Vec<u8>,
    Arc<rustls::ClientConfig>,
    std::thread::JoinHandle<()>,
) {
    let (certificate, client, server) = local_tls();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let peer = std::thread::spawn(move || {
        let tcp = listener.accept().unwrap().0;
        tcp.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let connection = rustls::ServerConnection::new(server).unwrap();
        let mut wire = rustls::StreamOwned::new(connection, tcp);
        let mut head = Vec::new();
        let mut byte = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            wire.read_exact(&mut byte).unwrap();
            head.push(byte[0]);
        }
        let head = String::from_utf8(head).unwrap();
        let key = head
            .lines()
            .find_map(|line| line.strip_prefix("Sec-WebSocket-Key: "))
            .unwrap()
            .trim();
        let accept = crate::stdlib::websocket::accept_key(key);
        write!(wire, "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n").unwrap();
        let (fin, opcode, payload) = client_frame(&mut wire).unwrap();
        assert!(fin);
        assert_eq!(opcode, 1);
        wire.write_all(&frame(true, 1, &payload)).unwrap();
        let (fin, opcode, payload) = client_frame(&mut wire).unwrap();
        assert!(fin);
        assert_eq!(opcode, 8);
        wire.write_all(&frame(true, 8, &payload)).unwrap();
    });
    (port, certificate, client, peer)
}

#[test]
fn the_rust_transport_echoes_and_closes_over_local_tls() {
    let (port, _certificate, client, peer) = tls_echo_peer();
    let transport = TcpSocketTransport::with_tls(client);
    let url = url::Url::parse(&format!("wss://localhost:{port}/echo")).unwrap();
    let mut socket = transport
        .connect(&url, 1024, &AbortSignal::default())
        .unwrap();
    socket.send_text("secure").unwrap();
    assert_eq!(socket.next().unwrap(), text("secure"));
    socket.close(1000, "tls done").unwrap();
    assert_eq!(
        socket.next().unwrap(),
        Incoming::Closed {
            code: 1000,
            reason: "tls done".into(),
        }
    );
    peer.join().unwrap();
}

/// Go through the production connection path, then inspect and read a clone of
/// the retained socket. Nonblocking mode is a property of the underlying
/// socket on every supported platform, including Windows' duplicated handle.
#[test]
fn retained_plain_and_tls_sockets_are_nonblocking_after_the_handshake() {
    for secure in [false, true] {
        let (transport, url, peer) = if secure {
            let (port, _, client, peer) = tls_echo_peer();
            (
                TcpSocketTransport::with_tls(client),
                format!("wss://localhost:{port}/echo"),
                Some(peer),
            )
        } else {
            let (port, _seen) = peer();
            (
                TcpSocketTransport::new(),
                format!("ws://127.0.0.1:{port}/echo"),
                None,
            )
        };
        let mut socket = transport
            .open_socket(
                &url::Url::parse(&url).unwrap(),
                1024,
                &AbortSignal::default(),
                &[],
            )
            .unwrap();
        let mut retained = socket.shutdown.try_clone().unwrap();
        assert_eq!(retained.read_timeout().unwrap(), None);
        assert_eq!(retained.write_timeout().unwrap(), None);
        let idle = retained.read(&mut [0; 1]);
        assert!(
            matches!(idle, Err(ref error) if error.kind() == std::io::ErrorKind::WouldBlock),
            "idle retained socket was not nonblocking: {idle:?}"
        );
        socket.send_text("after idle").unwrap();
        assert_eq!(socket.next().unwrap(), text("after idle"));
        socket.close(1000, "done").unwrap();
        assert_eq!(
            socket.next().unwrap(),
            Incoming::Closed {
                code: 1000,
                reason: "done".into()
            }
        );
        if let Some(peer) = peer {
            peer.join().unwrap();
        }
    }
}

#[test]
fn an_idle_connection_blocks_without_periodic_wakeups() {
    let (port, _seen) = peer();
    let observer = Arc::new(PumpObserver::default());
    let transport = TcpSocketTransport::with_pump_observer(Arc::clone(&observer));
    let socket = open_on(&transport, port, "/never", &AbortSignal::default()).unwrap();

    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while !observer.parked.load(Ordering::Acquire) && std::time::Instant::now() < deadline {
        std::thread::yield_now();
    }
    assert!(
        observer.parked.load(Ordering::Acquire),
        "the pump never entered its readiness wait"
    );
    // The socket's one initial writable edge can arrive after open returns.
    // Let setup readiness settle before measuring the idle interval.
    std::thread::sleep(Duration::from_millis(50));
    while !observer.parked.load(Ordering::Acquire) && std::time::Instant::now() < deadline {
        std::thread::yield_now();
    }
    let returns = observer.returns.load(Ordering::Acquire);
    std::thread::sleep(Duration::from_millis(150));
    assert!(observer.parked.load(Ordering::Acquire));
    assert_eq!(
        observer.returns.load(Ordering::Acquire),
        returns,
        "an idle pump returned from readiness without a command or socket event"
    );
    drop(socket);
}

#[test]
fn an_idle_pending_receive_blocks_without_writable_wakeups() {
    let (port, peer) = idle_peer_for_exit_test();
    let observer = Arc::new(PumpObserver::default());
    let transport = TcpSocketTransport::with_pump_observer(observer.clone());
    let controller = AbortController::new();
    let mut socket = open_on(&transport, port, "/idle-receive", &controller.signal()).unwrap();
    let receive = std::thread::spawn(move || socket.next());
    let deadline = Instant::now() + Duration::from_secs(2);
    while !observer.receiving.load(Ordering::Acquire) && Instant::now() < deadline {
        std::thread::yield_now();
    }
    // A negative observation over an idle interval, as for the idle socket
    // above, now with an outstanding receive and no peer traffic.
    std::thread::sleep(Duration::from_millis(50));
    let before = observer.returns.load(Ordering::Acquire);
    std::thread::sleep(Duration::from_millis(150));
    let after = observer.returns.load(Ordering::Acquire);
    let receiving = observer.receiving.load(Ordering::Acquire);
    controller.abort();
    assert!(receive.join().unwrap().is_err());
    peer.join().unwrap();
    assert!(receiving, "the pump never accepted the receive");
    assert_eq!(
        after, before,
        "an idle receive repeatedly woke on an empty write queue"
    );
}

#[cfg(test)]
fn idle_peer_for_exit_test() -> (u16, std::thread::JoinHandle<()>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let peer = std::thread::spawn(move || {
        let mut stream = listener.accept().unwrap().0;
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        server_handshake(&mut stream);
        let mut byte = [0u8; 1];
        while stream.read(&mut byte).unwrap_or(0) != 0 {}
    });
    (port, peer)
}

#[cfg(test)]
fn wait_for_pump_exit(observer: &PumpObserver, what: &str) {
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while !observer.exited.load(Ordering::Acquire) && std::time::Instant::now() < deadline {
        std::thread::yield_now();
    }
    assert!(
        observer.exited.load(Ordering::Acquire),
        "the {what} pump did not exit"
    );
}

#[test]
fn abort_wakes_and_ends_an_idle_pump() {
    let (port, peer) = idle_peer_for_exit_test();
    let observer = Arc::new(PumpObserver::default());
    let transport = TcpSocketTransport::with_pump_observer(Arc::clone(&observer));
    let controller = AbortController::new();
    let mut socket = open_on(&transport, port, "/idle-abort", &controller.signal()).unwrap();
    controller.abort();
    wait_for_pump_exit(&observer, "aborted idle");
    assert!(socket.next().is_err(), "abort remains an error, not EOF");
    drop(socket);
    peer.join().unwrap();
}

#[test]
fn dropping_the_last_handles_ends_an_idle_pump() {
    let (port, peer) = idle_peer_for_exit_test();
    let observer = Arc::new(PumpObserver::default());
    let transport = TcpSocketTransport::with_pump_observer(Arc::clone(&observer));
    let socket = open_on(&transport, port, "/idle-drop", &AbortSignal::default()).unwrap();
    let sender = socket.sender().unwrap();
    drop(sender);
    drop(socket);
    wait_for_pump_exit(&observer, "last-handle drop");
    peer.join().unwrap();
}

#[test]
fn a_real_peer_reset_closes_the_idle_pump_without_spinning() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (reset_now, reset_requested) = channel();
    let peer = std::thread::spawn(move || {
        let mut stream = listener.accept().unwrap().0;
        server_handshake(&mut stream);
        reset_requested.recv().unwrap();
        socket2::SockRef::from(&stream)
            .set_linger(Some(Duration::ZERO))
            .unwrap();
    });
    let observer = Arc::new(PumpObserver::default());
    let transport = TcpSocketTransport::with_pump_observer(Arc::clone(&observer));
    let mut socket = transport
        .open_socket(
            &url::Url::parse(&format!("ws://127.0.0.1:{port}/never")).unwrap(),
            1024,
            &AbortSignal::default(),
            &[],
        )
        .unwrap();

    reset_now.send(()).unwrap();
    let started = std::time::Instant::now();
    wait_for_pump_exit(&observer, "reset");
    assert!(started.elapsed() < Duration::from_secs(1));
    assert_eq!(
        socket.next().unwrap(),
        Incoming::Closed {
            code: 1006,
            reason: String::new(),
        }
    );
    assert!(!observer.parked.load(Ordering::Acquire));
    peer.join().unwrap();
}

/// Guards the linger cap under a peer that keeps sending after the close
/// handshake. On loopback the pump usually out-reads the peer and so also
/// stops at a WouldBlock; the per-read deadline check in `linger_close` is
/// what bounds a peer that never lets reads block.
#[test]
fn a_peer_flooding_after_the_close_cannot_hold_the_pump_past_its_linger_cap() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (closed_tx, closed_rx) = channel();
    let peer = std::thread::spawn(move || {
        let mut stream = listener.accept().unwrap().0;
        server_handshake(&mut stream);
        // The client's masked Close: 2-byte header, 4-byte mask, short payload.
        let mut header = [0u8; 2];
        stream.read_exact(&mut header).unwrap();
        assert_eq!(header[0], 0x88, "the client sent Close");
        let mut rest = vec![0u8; 4 + usize::from(header[1] & 0x7f)];
        stream.read_exact(&mut rest).unwrap();
        closed_tx.send(()).unwrap();
        stream.write_all(&[0x88, 0x02, 0x03, 0xe8]).unwrap();
        // The client half-closes when it starts lingering; flood only then.
        let mut byte = [0u8; 1];
        while stream.read(&mut byte).unwrap_or(0) != 0 {}
        let junk = [0u8; 16 << 10];
        while stream.write_all(&junk).is_ok() {}
    });
    let observer = Arc::new(PumpObserver::default());
    let transport = TcpSocketTransport::with_pump_observer(Arc::clone(&observer));
    let socket = open_on(
        &transport,
        port,
        "/flood-after-close",
        &AbortSignal::default(),
    )
    .unwrap();
    let sender = socket.sender().unwrap();
    sender.close(Some(1000), "bye").unwrap();
    closed_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("the peer received the Close");
    drop(sender);
    drop(socket);
    let deadline = std::time::Instant::now() + CLOSE_LINGER + Duration::from_secs(2);
    while !observer.exited.load(Ordering::Acquire) && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        observer.exited.load(Ordering::Acquire),
        "the pump outlived its {CLOSE_LINGER:?} linger cap under a post-close flood"
    );
    peer.join().unwrap();
}

#[test]
fn sha1_is_sha1() {
    let hex = |b: [u8; 20]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
    assert_eq!(
        hex(crate::stdlib::websocket::sha1(b"abc")),
        "a9993e364706816aba3e25717850c26c9cd0d89d"
    );
    assert_eq!(
        hex(crate::stdlib::websocket::sha1(b"")),
        "da39a3ee5e6b4b0d3255bfef95601890afd80709"
    );
    // RFC 6455 §1.3's worked example.
    assert_eq!(
        crate::stdlib::websocket::accept_key("dGhlIHNhbXBsZSBub25jZQ=="),
        "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
    );
}

include!("proxy.rs");
