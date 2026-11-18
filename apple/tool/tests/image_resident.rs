#[path = "../../../tools/browser/cargo.rs"]
mod tools;
use exact_apple_tool::{root, Result};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};
#[path = "images/network.rs"]
mod network;

fn exact(app: &Path, words: &[&str]) -> Value {
    let output = Command::new(tools::tool(
        &root(),
        "exact",
        &["-p", "exact-cli", "--bins"],
    ))
    .args(words)
    .arg("--json")
    .current_dir(app)
    .output()
    .unwrap();
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(output.status.success(), "{words:?}: {value}");
    value
}
struct Closing(PathBuf);
impl Drop for Closing {
    fn drop(&mut self) {
        let _ = Command::new(tools::tool(
            &root(),
            "exact",
            &["-p", "exact-cli", "--bins"],
        ))
        .args(["close", "--json"])
        .current_dir(&self.0)
        .output();
    }
}
fn find(dir: &Path, name: &str) -> Option<PathBuf> {
    for entry in fs::read_dir(dir).ok()?.flatten() {
        let p = entry.path();
        if p.file_name()?.to_str()? == name {
            return Some(p);
        }
        if p.is_dir() {
            if let Some(p) = find(&p, name) {
                return Some(p);
            }
        }
    }
    None
}
fn device_gone(devices: &Value, id: &str) -> bool {
    assert!(!id.is_empty());
    devices["devices"]
        .as_object()
        .unwrap()
        .values()
        .all(|rows| {
            rows.as_array()
                .unwrap()
                .iter()
                .all(|row| row["udid"].as_str().unwrap() != id)
        })
}
#[test]
fn simulator_cleanup_refuses_a_retained_device() {
    assert!(!device_gone(
        &json!({"devices":{"runtime":[{"udid":"owned"}]}}),
        "owned"
    ));
    assert!(device_gone(&json!({"devices":{"runtime":[]}}), "owned"));
}
fn close(app: &Path) {
    let lease: Value = serde_json::from_slice(
        &fs::read(
            find(&app.join(".exact"), "lease.json")
                .expect("the native run must have one live lease"),
        )
        .unwrap(),
    )
    .unwrap();
    let id = lease["device"].as_str().unwrap().to_owned();
    exact(app, &["close", "ios"]);
    exact(app, &["close"]);
    let devices = exact_apple_tool::run(
        "xcrun",
        &exact_apple_tool::strings(&["simctl", "list", "devices", "-j"]),
    )
    .unwrap();
    assert!(
        device_gone(&serde_json::from_str(&devices).unwrap(), &id),
        "closing the last holder retains its simulator"
    );
    eprintln!("closed lease's simulator is absent from the platform list");
}
fn app(name: &str) -> PathBuf {
    let out = root().join(format!(
        "target/image-resident-{}-{name}",
        std::process::id()
    ));
    fs::create_dir_all(out.join("assets")).unwrap();
    for file in ["app.contract", "app.json"] {
        fs::copy(root().join(format!("apps/{name}/{file}")), out.join(file)).unwrap();
    }
    out
}
#[test]
#[ignore = "opens the real command line on an owned simulator and measures the cached host"]
fn resident_warm_open() {
    let app = app("hello");
    let _closing = Closing(app.clone());
    exact(&app, &["open", "/"]);
    let began = Instant::now();
    let result = exact(&app, &["open", "ios", "/"]);
    let product: Value = serde_json::from_slice(
        &fs::read(find(&app.join(".exact"), "product.json").unwrap()).unwrap(),
    )
    .unwrap();
    let reading =
        json!({"milliseconds":began.elapsed().as_millis(), "product":product, "opened":result});
    fs::write(
        root().join("target/image-resident-warm.json"),
        serde_json::to_vec_pretty(&reading).unwrap(),
    )
    .unwrap();
    eprintln!("resident warm open: {reading}");
    close(&app);
}
fn failures(rows: &[Value]) -> Vec<&'static str> {
    let photos: Vec<_> = rows
        .iter()
        .filter(|r| {
            r["source"]
                .as_str()
                .is_some_and(|s| s.ends_with("/image") || s.ends_with("/slow"))
        })
        .collect();
    let mut failures = vec![];
    if photos.len() != 12 {
        failures.push("twelve image scene nodes");
    }
    if photos.iter().any(|r| {
        r["natural"] != json!([4000, 2000])
            || r["hasImage"] != true
            || r["sceneSource"] != r["source"]
    }) {
        failures.push("natural sizes and pixels");
    }
    if !rows.iter().any(|r| {
        r["source"].as_str().is_some_and(|s| s.ends_with("/fast"))
            && r["sceneSize"] == json!([40, 20])
            && r["natural"] == json!([40, 20])
    }) {
        failures.push("intrinsic image scene size");
    }
    failures
}
#[test]
fn resident_image_acceptance_refuses_missing_catalogue_pixels_and_sizes() {
    let mut rows: Vec<_> = (0..12)
        .map(|_| json!({"source":"http://127.0.0.1/image","sceneSource":"http://127.0.0.1/image","natural":[4000,2000],"hasImage":true}))
        .collect();
    rows.push(json!({"source":"http://127.0.0.1/fast","natural":[40,20],"sceneSize":[40,20]}));
    assert!(failures(&rows).is_empty());
    assert!(failures(&[]).contains(&"twelve image scene nodes"));
    for field in ["natural", "hasImage", "sceneSource"] {
        let mut seed = rows.clone();
        seed[0][field] = Value::Null;
        assert!(failures(&seed).contains(&"natural sizes and pixels"));
    }
    rows.last_mut().unwrap()["sceneSize"] = json!([0, 0]);
    assert!(failures(&rows).contains(&"intrinsic image scene size"));
}
#[test]
#[ignore = "exact open ios presents the twelve-image fixture on its own deleted simulator"]
fn resident_open_ios_shows_twelve_images_and_natural_sizes() -> Result<()> {
    let server = network::Server::start();
    let app = app("apple-images");
    let _closing = Closing(app.clone());
    let source = fs::read_to_string(app.join("app.contract")).unwrap();
    assert_eq!(source.matches("http://127.0.0.1:1").count(), 4);
    fs::write(
        app.join("app.contract"),
        source.replace("http://127.0.0.1:1", &server.base),
    )
    .unwrap();
    fs::copy(
        root().join("apps/apple-images/assets/sample.png"),
        app.join("assets/sample.png"),
    )
    .unwrap();
    exact(&app, &["open", "/"]);
    exact(&app, &["open", "ios", "/"]);
    let work = exact(&app, &["requests", "ios"]);
    let ticket = work["result"]["outstanding"][0]["ticket"]
        .as_u64()
        .unwrap()
        .to_string();
    let body = app.join("rows.json");
    fs::write(&body, serde_json::to_vec(&(0..12).map(|id| json!({"id":id,"url":format!("{}/{}",server.base,if id==11 {"slow"} else {"image"})})).collect::<Vec<_>>()).unwrap()).unwrap();
    exact(
        &app,
        &["answer", "ios", &ticket, "--body", body.to_str().unwrap()],
    );
    let until = Instant::now() + Duration::from_secs(30);
    let rows = loop {
        exact(&app, &["show", "ios", "repoint"]);
        let read: Vec<Value> = find(&app.join(".exact"), "witness.images.json")
            .and_then(|p| fs::read(p).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        if failures(&read).is_empty() {
            break read;
        }
        assert!(
            Instant::now() < until,
            "resident images: {:?}; {read:?}",
            failures(&read)
        );
        std::thread::sleep(Duration::from_millis(50));
    };
    fs::write(
        root().join("target/image-resident-scene.json"),
        serde_json::to_vec_pretty(&rows).unwrap(),
    )
    .unwrap();
    assert!(
        server
            .counts
            .lock()
            .unwrap()
            .get("/image")
            .copied()
            .unwrap_or(0)
            > 0
    );
    eprintln!("resident image scene: twelve row images at natural size 4000x2000; intrinsic scene 40x20; {} total image nodes", rows.len());
    close(&app);
    Ok(())
}
