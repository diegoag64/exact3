//! The resident development wire observes the same tab walk as the UIKit acceptance.
use exact_apple_tool::{build, root, simulator::Simulator, Result};
use serde_json::{json, Value};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixStream,
    time::{Duration, Instant},
};
fn send(stream: &mut BufReader<UnixStream>, record: Value) -> Value {
    writeln!(stream.get_mut(), "{record}").unwrap();
    let mut line = String::new();
    stream.read_line(&mut line).unwrap();
    serde_json::from_str(&line).unwrap()
}
fn texts(stream: &mut BufReader<UnixStream>, id: &str) -> Value {
    send(stream, json!({"texts":id}))
}
#[test]
#[ignore = "reads real UIKit through the resident socket on an owned simulator"]
fn tab_observations_follow_presented_content() -> Result<()> {
    let out = root().join("target/native-tabs/observations");
    fs::create_dir_all(&out).unwrap();
    let product = build::build_resident_from(
        "tabs-observation",
        &out,
        &root().join("apps/apple-tabs/app.contract"),
    )?;
    let mut device = Simulator::named(&format!("tab-observations-{}", std::process::id()))?;
    let socket = format!("/tmp/ex3-tabs-{}.sock", std::process::id());
    let _ = fs::remove_file(&socket);
    let result = (|| -> Result<()> {
        device.install(&product)?;
        let witness = out.join("witness");
        let pid = device.start(
            &product,
            &[
                "--host-socket",
                &socket,
                "--host-witness",
                witness.to_str().unwrap(),
            ],
        )?;
        let until = Instant::now() + Duration::from_secs(30);
        let mut stream = loop {
            if let Ok(s) = UnixStream::connect(&socket) {
                s.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
                break BufReader::new(s);
            }
            assert!(Instant::now() < until, "resident socket");
            std::thread::sleep(Duration::from_millis(20));
        };
        let mut transcript = vec![send(&mut stream, json!({"open":"/"}))];
        for (button, expected) in [
            (None, "Products"),
            (Some("tab-search"), "Search products"),
            (Some("tab-saved"), "Saved products"),
            (Some("tab-home"), "Products"),
            (Some("pending"), "Product detail"),
            (Some("tab-search"), "Search products"),
            (Some("tab-home"), "Product detail"),
        ] {
            if let Some(id) = button {
                let r = send(&mut stream, json!({"press":id}));
                assert!(r["error"].is_null(), "{r}");
                transcript.push(r);
            }
            let whole = texts(&mut stream, "");
            let structural = texts(&mut stream, "root");
            let has = |r: &Value| {
                r["result"]["Ok"]["texts"]
                    .as_array()
                    .is_some_and(|v| v.contains(&json!(expected)))
            };
            transcript.extend([whole.clone(), structural.clone()]);
            assert!(
                has(&whole) && has(&structural),
                "expected {expected}: whole {whole}; structural {structural}"
            );
        }
        send(&mut stream, json!("back"));
        let requests = send(&mut stream, json!("requests"));
        let capability = requests["result"]["Ok"]["requests"][0]["capability"].clone();
        assert!(!capability.is_null(), "{requests}");
        let reply = exact_session_host::Record::Reply {
            capability: serde_json::from_value(capability).unwrap(),
            reply: exact_session_host::Completion::Response {
                status: 200,
                headers: vec![],
                body: b"[{\"id\":1,\"title\":\"Canvas tote\"}]".to_vec(),
            },
        };
        let delivered = send(&mut stream, serde_json::to_value(reply).unwrap());
        assert_eq!(
            delivered["result"]["Ok"]["replied"], "Accepted",
            "{delivered}"
        );
        let loaded = texts(&mut stream, "");
        transcript.push(loaded.clone());
        assert!(loaded.to_string().contains("Canvas tote"), "{loaded}");
        fs::write(
            out.join("wire.json"),
            serde_json::to_vec_pretty(&transcript).unwrap(),
        )
        .unwrap();
        device.stop(pid)?;
        Ok(())
    })();
    let _ = fs::remove_file(socket);
    let deleted = device.delete();
    result?;
    deleted
}
