use super::*;
use std::{io::Write, net::TcpStream, time::Duration};
#[path = "../carrier/server.rs"]
#[allow(dead_code)]
mod server;

#[test]
#[ignore = "runs notes and wrong-base recovery over loopback on its own simulator"]
fn notes_transport() -> Result<()> {
    let (steps, plan) = prepare()?;
    let mut expected = oracle(&steps, &plan);
    for row in &mut expected {
        if row["delivery"] == "Cancelled" || row["delivery"] == "Consumed" {
            row["delivery"] = json!("Ignored");
        }
    }
    crate::hourly::catalogue(true)?;
    let product = build::build_app(
        Options {
            reference: false,
            simulator: true,
            development: true,
        },
        "notes",
    )?;
    fs::write(
        product.bundle.join("steps.json"),
        serde_json::to_vec(&steps).unwrap(),
    )
    .unwrap();
    exact_apple_tool::run(
        "/usr/bin/codesign",
        &exact_apple_tool::strings(&["--force", "--sign", "-", product.bundle.to_str().unwrap()]),
    )?;
    let mut device = Simulator::create()?;
    eprintln!("transport simulator {}", device.id);
    device.install(&product)?;
    let documents = device.documents(&product)?;
    let mut failures = Vec::new();
    for seed in ["", "wrong-base"] {
        for name in ["wire-step.json", "wire-continue.json"] {
            let _ = fs::remove_file(documents.join(name));
        }
        let mut server = server::Server::new();
        let name = format!(
            "notes-wire-{}.json",
            if seed.is_empty() { "control" } else { seed }
        );
        let _ = fs::remove_file(documents.join(&name));
        let pid = device.start(
            &product,
            &[
                "--notes-suite",
                "--transport-origin",
                &server.origin,
                "--tree",
                &name,
                "--applier-seed",
                seed,
            ],
        )?;
        let mut sockets: BTreeMap<String, TcpStream> = BTreeMap::new();
        let mut aborted = 0;
        for (index, step) in steps.iter().enumerate() {
            let until = Instant::now() + Duration::from_secs(30);
            loop {
                if let Ok(bytes) = fs::read(documents.join("wire-step.json")) {
                    let row: Value = serde_json::from_slice(&bytes).unwrap();
                    if row["step"] == index {
                        break;
                    }
                }
                if Instant::now() > until {
                    return Err(format!(
                        "no wire checkpoint {index}: {:?}",
                        fs::read_to_string(documents.join(&name))
                    )
                    .into());
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            for work in step["work"].as_array().into_iter().flatten() {
                let path = work["url"]
                    .as_str()
                    .unwrap()
                    .strip_prefix("https://notes.example")
                    .unwrap();
                let mut socket = server.accept(path);
                if index == 2 {
                    socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\nConnection: close\r\n\r\n{").unwrap();
                }
                sockets.insert(work["label"].as_str().unwrap().into(), socket);
            }
            for label in step["cancelled"].as_array().into_iter().flatten() {
                let mut socket = sockets.remove(label.as_str().unwrap()).unwrap();
                server::Server::aborted(&mut socket);
                aborted += 1;
            }
            if let Some(reply) = step.get("reply") {
                if step["verdict"].is_null() {
                    let mut socket = sockets.remove(reply["to"].as_str().unwrap()).unwrap();
                    server::Server::answer(
                        &mut socket,
                        200,
                        reply["bytes"].as_str().unwrap().as_bytes(),
                    );
                }
            }
            fs::write(
                documents.join("wire-continue.json"),
                json!({"step":index}).to_string(),
            )
            .unwrap();
        }
        let record = device.tree(&product, &name, pid)?;
        pixel_evidence(&device, &product, &name)?;
        device.stop(pid)?;
        if let Err(error) = compare(&record, &expected) {
            failures.push(format!("{seed:?}: {error}"));
        }
        if aborted != 1 || server.received.len() != 3 {
            failures.push(format!(
                "{seed:?}: server received {} requests and {aborted} aborts",
                server.received.len()
            ));
        }
        let rows = record["notes"].as_array().ok_or("no wire notes records")?;
        assert_eq!(
            rows.iter()
                .map(|row| row["wireDeliveries"].as_u64().unwrap())
                .collect::<Vec<_>>(),
            vec![0, 1, 1, 1, 1, 1, 2, 2, 2, 2, 2],
            "late or duplicate arrival reached the engine"
        );
        for (i, row) in rows.iter().enumerate() {
            eprintln!(
                "wire {seed:?} step {} {}: {}",
                i + 1,
                row["name"],
                row["checks"]
            );
        }
        eprintln!(
            "wire {seed:?}: {} steps, {} received, {aborted} aborts",
            rows.len(),
            server.received.len()
        );
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    Ok(())
}
