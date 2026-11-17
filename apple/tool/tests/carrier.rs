//! Scripted engine answers judge the platform carrier over controlled loopback sockets.
#![cfg(target_os = "macos")]
use exact_apple_tool::{root, run, simulator::Simulator, strings};
use serde_json::{json, Value};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    process::{Child, ChildStdin, Command, Stdio},
};
#[path = "carrier/schedules.rs"]
mod schedules;
#[path = "carrier/server.rs"]
mod server;

struct Host {
    errors: std::path::PathBuf,
    child: Child,
    input: ChildStdin,
    output: BufReader<std::process::ChildStdout>,
}
impl Host {
    fn start(seed: &str, origin: &str, device: &Simulator) -> Self {
        let errors = root().join(format!("target/carrier/stderr-{seed}.log"));
        let mut child = Command::new("xcrun")
            .args(["simctl", "spawn", &device.id])
            .arg(root().join("target/carrier/compare"))
            .current_dir(root())
            .stderr(fs::File::create(&errors).unwrap())
            .args([seed, origin])
            .arg(root().join("target/carrier/notes.plan"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        Self {
            errors,
            child,
            input,
            output,
        }
    }
    fn step(&mut self, step: Value) -> Value {
        writeln!(self.input, "{step}").unwrap();
        self.input.flush().unwrap();
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        assert!(
            !line.is_empty(),
            "carrier comparison exited before replying: {}",
            fs::read_to_string(&self.errors).unwrap()
        );
        serde_json::from_str(&line).unwrap_or_else(|e| panic!("carrier output {line}: {e}"))
    }
}
impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
fn build() {
    fs::create_dir_all(root().join("target/carrier")).unwrap();
    let plan = contract::compile_path_mapped(&root().join("apps/notes/app.contract"))
        .unwrap()
        .0;
    fs::write(root().join("target/carrier/notes.plan"), plan.encode()).unwrap();
    fs::write(root().join("target/carrier/Scene.h"), exact_scene::C_HEADER).unwrap();
    run(
        "cargo",
        &strings(&[
            "rustc",
            "-p",
            "exact-apple-transport",
            "--lib",
            "--release",
            "--crate-type",
            "staticlib",
            "--target",
            "aarch64-apple-ios-sim",
            "--target-dir",
            "target/carrier/host",
        ]),
    )
    .unwrap();
    let sdk = exact_apple_tool::sdk_tool("xcrun", &strings(&["--sdk", "iphonesimulator", "--show-sdk-path"])).unwrap();
    run(
        "xcrun",
        &strings(&[
            "swiftc",
            "-sdk",
            &sdk,
            "-target",
            "arm64-apple-ios16.0-simulator",
            "-swift-version",
            "5",
            "-D",
            "CARRIER_CHECK",
            "-import-objc-header",
            "apple/transport/Carrier.h",
            "-I",
            "target/carrier",
            "-I",
            "apple/include",
            "apple/transport/Carrier.swift",
            "apple/tests/swift/CarrierComparison.swift",
            "target/carrier/host/aarch64-apple-ios-sim/release/libexact_apple_transport.a",
            "-framework",
            "Security",
            "-liconv",
            "-o",
            "target/carrier/compare",
        ]),
    )
    .unwrap();
}
#[test]
#[ignore = "builds the URLSession comparison on its own simulator and controls loopback sockets"]
fn carrier_comparison() {
    let _build_lock = byte_build_lock();
    build();
    let device = Simulator::create().unwrap();
    eprintln!("comparison simulator {}", device.id);
    let mut failures = Vec::new();
    for seed in [
        "",
        "late",
        "no-cancel",
        "twice",
        "off-turn",
        "no-bound",
        "redirect",
    ] {
        let result = std::panic::catch_unwind(|| schedules::run(seed, &device));
        eprintln!(
            "carrier seed {seed:?}: {}",
            if result.is_ok() { "passes" } else { "refused" }
        );
        let wanted = match seed {
            "late" => "retired request",
            "no-cancel" => "server did not see client abort",
            "twice" => "deliveries",
            "off-turn" => "engine-turn",
            "no-bound" => "body-ceiling",
            "redirect" => "redirect-admission",
            _ => "",
        };
        match result {
            Ok(()) if !seed.is_empty() => failures.push(format!("seed {seed}: escaped")),
            Err(error) => {
                let message = error
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| error.downcast_ref::<&str>().map(|s| s.to_string()))
                    .unwrap_or_default();
                if seed.is_empty() || !message.contains(wanted) {
                    failures.push(format!("seed {seed:?}: wrong refusal: {message}"));
                }
            }
            _ => {}
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
#[ignore = "sends a declared numeric request through URLSession on its own simulator"]
fn declared_request_whole_number_reaches_the_wire() {
    let _build_lock = byte_build_lock();
    let plan = contract::compile(
        "shape Reply\n  count: number\nsource sendNumber(count: number) as shape Reply\n  url \"https://notes.example/number\"\n  method \"POST\"\n  body json\ncomponent Numbers\n  resource answer = sendNumber(24) as shape Reply else empty()\n  view\n    text `${answer.count}`\n",
    )
    .unwrap();
    build();
    fs::write(root().join("target/carrier/notes.plan"), plan.encode()).unwrap();
    let device = Simulator::create().unwrap();
    let mut server = server::Server::new();
    let mut host = Host::start("", &server.origin, &device);
    let _ = host.step(json!({}));
    let mut socket = server.accept("/number");
    let body: Vec<u8> = serde_json::from_value(server.received[0]["body"].clone()).unwrap();
    let accepts = |bytes: &[u8]| bytes == br#"{"count":24}"#;
    assert!(
        !accepts(br#"{"count":24.0}"#),
        "the old writer seed escapes"
    );
    assert!(
        accepts(&body),
        "numeric request wire bytes: {:?}",
        String::from_utf8_lossy(&body)
    );
    assert_eq!(server.received.len(), 1);
    assert_eq!(server.received[0]["method"], "POST");
    server::Server::answer(&mut socket, 200, br#"{"count":24}"#);
    let row =
        host.step(json!({"await":true,"reply":{"to":0,"status":200,"body":"{\"count\":24}"}}));
    assert_eq!(row["violations"], json!([]));
    assert_eq!(row["native"]["texts"], row["script"]["texts"]);
    eprintln!("declared request on simulator: POST /number, body {} ({} bytes), one request; old 24.0 seed refused", String::from_utf8_lossy(&body), body.len());
}

#[test]
#[ignore = "links unsigned device size specimens"]
fn carrier_device_bytes() {
    let _build_lock = byte_build_lock();
    fs::create_dir_all(root().join("target/carrier")).unwrap();
    use exact_apple_tool::build::{self, Options};
    build::prebuild(false).unwrap();
    let options = Options {
        simulator: false,
        development: false,
        reference: false,
    };
    let (plain, hello, notes_plain, notes) = build::byte_specimens(options).unwrap();
    let sizes=|p: &build::Product|json!({"executable":p.executable_bytes,"bundle":p.bundle_bytes});
    assert_eq!(sizes(&hello),sizes(&plain),"unused transport archive costs hello bytes");
    assert_eq!(hello.ledger, plain.ledger, "unused transport archive changes hello groups");
    let symbols=fs::read_to_string(hello.bundle.parent().unwrap().join("symbols.txt")).unwrap();
    assert!(!symbols.contains("URLCarrier") && !symbols.contains("exact_carrier_"),"hello retains unused transport symbols");
    let before=json!({"hello":sizes(&plain),"notes":sizes(&notes_plain)});
    let reading=json!({"hello":sizes(&hello),"notes":sizes(&notes)});
    fs::write(root().join("target/carrier/device-final-before.json"),before.to_string()).unwrap();
    eprintln!("device before {before}");
    fs::write(
        root().join("target/carrier/device-after.json"),
        reading.to_string(),
    )
    .unwrap();
    eprintln!("device bytes {reading}");
}

#[path = "carrier/launch_link.rs"]
mod launch_link;

fn byte_build_lock() -> fs::File {
    use std::os::fd::AsRawFd;
    fs::create_dir_all(root().join("target/skelios")).unwrap();
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(root().join("target/skelios/byte-build.lock"))
        .unwrap();
    assert_eq!(unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) }, 0);
    file
}
