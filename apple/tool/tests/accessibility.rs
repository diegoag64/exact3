//! The product screen's roles and states, read through UIKit's accessibility on a simulator,
//! equal a hand-built UIKit screen of the same content before and after each state change.
#[path = "hourly/mod.rs"]
mod hourly;
use exact_apple_tool::{
    build::{self, Options},
    root,
    simulator::Simulator,
    Result,
};
use std::fs;

#[test]
#[ignore = "builds the product screen and presents it on a dedicated simulator"]
fn the_product_screen_reads_as_a_hand_built_uikit_screen_through_each_state_change() -> Result<()> {
    hourly::catalogue(true)?;
    let options = Options {
        simulator: true,
        development: true,
        reference: false,
    };
    let product = build::build_app(options, "product-tabs")?;
    let resident = build::build_resident_from(
        "accessibility",
        &root().join("target/accessibility-resident"),
        &root().join("apps/product-tabs/app.contract"),
    )?;
    let mut device = Simulator::named(&format!("aacc1-access-{}", std::process::id()))?;
    let result = (|| -> Result<()> {
        for (kind, product) in [("app", &product), ("resident", &*resident)] {
            device.install(product)?;
            let out = root().join("target/aacc1-accessibility");
            fs::create_dir_all(&out).map_err(|e| e.to_string())?;
            // Each seed mutates one behaviour the presenter claims; the check must name it.
            for (seed, refusal) in [
                ("control", ""),
                ("steals-inline-dialog", "tree after Delete item"),
                ("modal-without-name", "announcements:"),
                ("tab-without-selected", "tree first revision"),
                ("recreates-on-state", "identity after Reviews"),
                ("hidden-reachable", "tree after Hide promo"),
                ("dialog-behind-reachable", "tree after Delete item"),
                ("container-swallows", "tree first revision"),
                ("progress-keeps-value", "tree after Upload more"),
            ] {
                let report = device.documents(product)?.join("accessibility.json");
                let _ = fs::remove_file(&report);
                let socket = socket_path("product");
                let witness = root().join("target/accessibility-witness");
                let _ = fs::remove_file(&socket);
                let pid = device.start(
                    product,
                    &[
                        "--accessibility-suite",
                        "--applier-seed",
                        seed,
                        "--host-socket",
                        socket.to_str().unwrap(),
                        "--host-witness",
                        witness.to_str().unwrap(),
                    ],
                )?;
                let _stream = if kind == "resident" {
                    Some(open_resident(pid, "product")?)
                } else {
                    None
                };
                let row = device.tree(product, "accessibility.json", pid)?;
                device.stop(pid)?;
                fs::write(
                    out.join(format!("{kind}-{seed}.json")),
                    serde_json::to_vec_pretty(&row).unwrap(),
                )
                .map_err(|e| e.to_string())?;
                let failures: Vec<String> = row["failures"]
                    .as_array()
                    .ok_or("the report has no failures")?
                    .iter()
                    .map(|f| f.as_str().unwrap_or_default().to_string())
                    .collect();
                eprintln!("{kind} {seed}: {failures:?}");
                if refusal.is_empty() {
                    assert!(failures.is_empty(), "control: {failures:#?}");
                    assert_eq!(
                        row["steps"].as_array().map(Vec::len),
                        Some(11),
                        "every state compared"
                    );
                } else {
                    assert!(
                        failures.iter().any(|f| f.starts_with(refusal)),
                        "seed {seed} escaped: {failures:#?}"
                    );
                }
            }
        }
        Ok(())
    })();
    let deleted = device.delete();
    result?;
    deleted
}

/// The fixture's device bytes, recorded in the lane report, and selection by use read from the
/// link maps: the fixture links the reader of state and its publisher; hello links neither
/// (the device ratchet holds hello's bytes).
#[test]
#[ignore = "links the product screen's device product from the prepared catalogue"]
fn the_product_screen_links_the_reader_of_state_and_hello_does_not() -> Result<()> {
    hourly::catalogue(false)?;
    let live = |map: &str, symbol: &str| {
        map.lines()
            .any(|l| l.ends_with(symbol) && !l.starts_with("<<dead>>"))
    };
    let options = Options {
        simulator: false,
        development: false,
        reference: false,
    };
    let hello = build::build(options)?;
    let product = build::build_app(options, "product-tabs")?;
    let map = |p: &build::Product| {
        String::from_utf8_lossy(&fs::read(p.bundle.parent().unwrap().join("link.map")).unwrap())
            .into_owned()
    };
    for symbol in ["_exact_links_accessibility_walk", "exact_scene6access4read"] {
        assert!(live(&map(&product), symbol), "the fixture links {symbol}");
        assert!(!live(&map(&hello), symbol), "hello links {symbol}");
    }
    let source = mixed_source()?;
    let mixed = build::build_app_from(options, "image-accessibility", &source)?;
    let images = build::build_app(options, "apple-images")?;
    for (product, expected) in [(&mixed, true), (&images, false), (&hello, false)] {
        assert_eq!(
            live(&map(product), "_exact_images_clock_shown_take_accessible"),
            expected
        );
        assert_eq!(
            live(&map(product), "exact_scene_images6access4read"),
            expected
        );
    }
    eprintln!(
        "mixed device: executable {} bytes, bundle {} bytes; state reader selected by use",
        mixed.executable_bytes, mixed.bundle_bytes
    );
    eprintln!(
        "product-tabs: executable {} bytes, bundle {} bytes",
        product.executable_bytes, product.bundle_bytes
    );
    eprintln!(
        "hello: executable {} bytes, bundle {} bytes",
        hello.executable_bytes, hello.bundle_bytes
    );
    Ok(())
}

fn socket_path(fixture: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("aimg-access-{fixture}-{}.sock", std::process::id()))
}
fn open_resident(_pid: i32, fixture: &str) -> Result<std::os::unix::net::UnixStream> {
    use std::{
        io::{BufRead, BufReader, Write},
        os::unix::net::UnixStream,
        time::{Duration, Instant},
    };
    let until = Instant::now() + Duration::from_secs(30);
    let mut stream = loop {
        match UnixStream::connect(socket_path(fixture)) {
            Ok(s) => break s,
            Err(e) if Instant::now() >= until => return Err(e.to_string().into()),
            Err(_) => std::thread::sleep(Duration::from_millis(20)),
        }
    };
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .map_err(|e| e.to_string())?;
    stream
        .write_all(b"{\"open\":\"/\"}\n")
        .map_err(|e| e.to_string())?;
    let mut reply = String::new();
    BufReader::new(&mut stream)
        .read_line(&mut reply)
        .map_err(|e| e.to_string())?;
    let value: serde_json::Value = serde_json::from_str(&reply).map_err(|e| e.to_string())?;
    assert!(value.get("error").is_none(), "{value}");
    Ok(stream)
}

#[test]
#[ignore = "presents an image inside a tab panel in release and in the shared development host"]
fn images_and_accessibility_share_the_published_state() -> Result<()> {
    hourly::catalogue(true)?;
    let source = mixed_source()?;
    let release = build::build_app_from(
        Options {
            simulator: true,
            development: false,
            reference: false,
        },
        "image-accessibility",
        &source,
    )?;
    let resident = build::build_resident_from(
        "mixed",
        &root().join("target/image-accessibility-resident"),
        &source,
    )?;
    let mut device = Simulator::named(&format!("image-accessibility-{}", std::process::id()))?;
    let result = (|| -> Result<()> {
        for (kind, product) in [("release", &release), ("resident", &*resident)] {
            device.install(product)?;
            for seed in if kind == "release" {
                vec!["control"]
            } else {
                vec!["control", "tab-without-selected"]
            } {
                let report = device.documents(product)?.join("image-accessibility.json");
                let _ = fs::remove_file(&report);
                let socket = socket_path("images");
                let _ = fs::remove_file(&socket);
                let witness = root().join("target/mixed-witness");
                let pid = device.start(
                    product,
                    &[
                        "--image-accessibility-suite",
                        "--applier-seed",
                        seed,
                        "--host-socket",
                        socket.to_str().unwrap(),
                        "--host-witness",
                        witness.to_str().unwrap(),
                    ],
                )?;
                let _stream = if kind == "resident" {
                    Some(open_resident(pid, "images")?)
                } else {
                    None
                };
                let row = device.tree(product, "image-accessibility.json", pid)?;
                device.stop(pid)?;
                eprintln!("mixed {kind} {seed}: {row}");
                if seed == "control" {
                    assert_eq!(row["failures"], serde_json::json!([]));
                    assert_eq!(row["steps"].as_array().unwrap().len(), 2);
                } else {
                    assert!(row["failures"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|s| s.as_str().unwrap().contains("tab selected")));
                }
                // Created here: no other test may be assumed to have run first.
                fs::create_dir_all(root().join("target/lane")).map_err(|e| e.to_string())?;
                fs::write(
                    root().join(format!("target/lane/mixed-{kind}-{seed}.json")),
                    serde_json::to_vec_pretty(&row).unwrap(),
                )
                .map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    })();
    let deleted = device.delete();
    result?;
    deleted
}

fn mixed_source() -> Result<std::path::PathBuf> {
    let source = root().join("target/image-accessibility-source");
    fs::create_dir_all(&source).map_err(|e| e.to_string())?;
    fs::copy(
        root().join("apple/tool/tests/images/accessibility.contract"),
        source.join("app.contract"),
    )
    .map_err(|e| e.to_string())?;
    fs::copy(root().join("apps/hello/app.json"), source.join("app.json"))
        .map_err(|e| e.to_string())?;
    Ok(source.join("app.contract"))
}
