use super::*;
use server::Server;
fn compare(row: Value) {
    assert_eq!(row["violations"], json!([]), "carrier comparison: {row}");
    for field in [
        "released",
        "cancelled",
        "deliveries",
        "answers",
        "url",
        "turns",
        "texts",
    ] {
        assert_eq!(
            row["native"][field], row["script"][field],
            "engine comparison {field}: {row}"
        );
    }
}
fn step(host: &mut Host, value: Value) {
    compare(host.step(value));
}
fn body(name: &str) -> String {
    fs::read_to_string(root().join("apps/notes/data").join(name)).unwrap()
}
fn received(host: &mut Host, server: &Server) {
    step(host, json!({"received":server.received}));
}
pub fn run(seed: &str, device: &Simulator) -> Result<(usize, Duration), String> {
    let mut boots = 0;
    let mut elapsed = Duration::ZERO;
    let mut start = |origin: &str| -> Result<Host, String> {
        let before = Instant::now();
        let host = Host::start(seed, origin, device)?;
        boots += 1;
        elapsed += before.elapsed();
        Ok(host)
    };
    let list_body = body("notes.json");
    let note = body("note-1.json");
    {
        let mut server = Server::new();
        let mut host = start(&server.origin)?;
        step(&mut host, json!({"open":"/"}));
        let mut list = server.accept("/notes");
        Server::answer(&mut list, 200, list_body.as_bytes());
        drop(list);
        step(
            &mut host,
            json!({"await":true,"reply":{"to":0,"status":200,"body":list_body}}),
        );
        step(&mut host, json!({"open":"/notes/1"}));
        let mut late = server.accept("/notes/1");
        // Partial body keeps the connection alive so cancellation has a server-side witness.
        late.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\nConnection: close\r\n\r\n{")
            .unwrap();
        step(&mut host, json!({"open":"/"}));
        Server::aborted(&mut late);
        step(&mut host, json!({"quiet":true}));
        step(&mut host, json!({"open":"/notes/1"}));
        let mut detail = server.accept("/notes/1");
        Server::answer(&mut detail, 200, note.as_bytes());
        drop(detail);
        step(
            &mut host,
            json!({"await":true,"reply":{"to":2,"status":200,"body":note}}),
        );
        received(&mut host, &server);
    }
    for reverse in [false, true] {
        let mut server = Server::new();
        let mut host = start(&server.origin)?;
        step(&mut host, json!({"open":"/notes/1"}));
        let mut sockets = server.pair("/notes", "/notes/1");
        for which in if reverse { [1, 0] } else { [0, 1] } {
            let status = if which == 0 { 200 } else { 503 };
            let bytes = if which == 0 {
                list_body.as_str()
            } else {
                "unavailable"
            };
            Server::answer(&mut sockets[which], status, bytes.as_bytes());
            step(
                &mut host,
                json!({"await":true,"reply":{"to":which,"status":status,"body":bytes}}),
            );
        }
        received(&mut host, &server);
    }
    for over in [false, true] {
        let mut server = Server::new();
        let mut host = start(&server.origin)?;
        step(&mut host, json!({"open":"/notes/1"}));
        let mut sockets = server.pair("/notes", "/notes/1");
        Server::answer(&mut sockets[0], 200, list_body.as_bytes());
        step(
            &mut host,
            json!({"await":true,"reply":{"to":0,"status":200,"body":list_body}}),
        );
        let bytes = format!(
            "{note}{}",
            " ".repeat(1_048_576 - note.len() + usize::from(over))
        );
        Server::answer(&mut sockets[1], 200, bytes.as_bytes());
        step(
            &mut host,
            json!({"await":true,"reply":{"to":1,"status":200,"body":bytes,"over":over}}),
        );
        received(&mut host, &server);
    }
    {
        let mut server = Server::new();
        let mut host = start(&server.origin)?;
        step(&mut host, json!({"open":"/"}));
        let mut reset = server.accept("/notes");
        reset
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 999\r\nConnection: close\r\n\r\n{")
            .unwrap();
        Server::reset(reset);
        step(
            &mut host,
            json!({"await":true,"reply":{"to":0,"failed":"network"}}),
        );
        received(&mut host, &server);
    }
    {
        let mut host = start("http://127.0.0.1:1")?;
        step(
            &mut host,
            json!({"await":true,"reply":{"to":0,"failed":"network"}}),
        );
    }
    {
        let mut server = Server::new();
        let mut host = start(&server.origin)?;
        let destination = Server::new();
        step(&mut host, json!({"open":"/"}));
        let mut redirect = server.accept("/notes");
        write!(redirect,"HTTP/1.1 302 Found\r\nLocation: {}/stolen\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",destination.origin).unwrap();
        drop(redirect);
        let unadmitted=destination.contacted();
        step(
            &mut host,
            json!({"await":true,"unadmitted":unadmitted,"reply":{"to":0,"failed":"redirect"}}),
        );
        received(&mut host, &server);
    }
    Ok((boots, elapsed))
}
