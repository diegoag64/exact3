//! A real simulator leg checks reuse, isolation and stage readings together.
use exact_session_host::{Host, Record};
use exact_session_ios::Ios;
use serde_json::{json, Value};
use std::{fs, path::Path, time::Instant};
#[path = "support/load.rs"]
mod load;

fn clipboard(device: &str, text: &str) {
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    let mut child = Command::new("xcrun")
        .args(["simctl", "pbcopy", device])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
    assert!(child.wait().unwrap().success());
}
fn pasted(device: &str) -> String {
    exact_apple_tool::run(
        "xcrun",
        &exact_apple_tool::strings(&["simctl", "pbpaste", device]),
    )
    .unwrap()
}

fn state(device: &str) -> String {
    let list: Value = serde_json::from_str(
        &exact_apple_tool::run(
            "xcrun",
            &exact_apple_tool::strings(&["simctl", "list", "devices", "-j"]),
        )
        .unwrap(),
    )
    .unwrap();
    let pin = exact_apple_tool::simulator::pin();
    let found = list["devices"][pin.runtime]
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["udid"] == device))
        .expect("the leased device is listed on the pinned runtime");
    assert_eq!(found["deviceTypeIdentifier"], pin.device_type);
    found["state"].as_str().unwrap().into()
}

fn launch(id: &str, app: &Path, root: &Path) -> (Ios, u128) {
    let start = Instant::now();
    let mut host = Ios::launch(id, app, root).unwrap();
    assert!(host.send(Record::Open("/".into())).result.is_ok());
    (host, start.elapsed().as_millis())
}

#[test]
#[ignore = "leases real simulators and runs the platform cleanup path"]
fn booted_devices_are_reused_and_previous_data_is_gone() {
    let root = exact_apple_tool::root();
    let out = root.join(format!("target/pool-real-{}", std::process::id()));
    let app = out.join("app");
    exact_session::copy_app(&root.join("apps/hello"), &app).unwrap();
    let prefix = format!("pool-{}", std::process::id());
    let (keeper, cold) = launch(&format!("{prefix}-keeper"), &app, &out.join("keeper"));
    let id = format!("{prefix}-next");
    let (mut first, first_ms) = launch(&id, &app, &out.join("first"));
    let device = first.device_id().unwrap().to_string();
    let refused = Ios::launch(&format!("{prefix}-contender"), &app, &out.join("contender"))
        .err()
        .expect("both pool devices are leased; a third open must contend");
    assert!(
        refused.contains("pool limit 2")
            && refused.contains(&format!("{prefix}-keeper"))
            && refused.contains(&id)
            && refused.contains("until released"),
        "{refused}"
    );
    let product: Value = serde_json::from_slice(
        &fs::read(out.join("first").join(&id).join("product.json")).unwrap(),
    )
    .unwrap();
    let container = exact_apple_tool::run(
        "xcrun",
        &exact_apple_tool::strings(&[
            "simctl",
            "get_app_container",
            &device,
            product["identifier"].as_str().unwrap(),
            "data",
        ]),
    )
    .unwrap();
    let marker = Path::new(&container).join("Documents/previous-holder");
    fs::create_dir_all(marker.parent().unwrap()).unwrap();
    fs::write(&marker, "private session data").unwrap();
    clipboard(&device, "previous holder pasteboard");
    assert_eq!(pasted(&device), "previous holder pasteboard");
    let close = Instant::now();
    assert!(first.send(Record::Close).result.is_ok());
    let cleanup_ms = close.elapsed().as_millis();
    let booted_before = state(&device) == "Booted";
    let before = load::load();
    let (second, warm_ms) = launch(&id, &app, &out.join("second"));
    let after = load::load();
    let at = if after.one_minute > before.one_minute {
        after
    } else {
        before
    };
    let bound_ms = load::bound_ms(3000, at);
    let reused = second.device_id() == Some(device.as_str());
    let clean = !marker.exists();
    let clipboard_clean = pasted(&device).is_empty();
    eprintln!(
        "{}",
        json!({"cold_ms":cold,"second_session_ms":first_ms,
        "warm_ms":warm_ms,"bound_ms":bound_ms,"load":at.one_minute,"cores":at.cores,
        "booted_before":booted_before,"cleanup_ms":cleanup_ms,"reused":reused,"clean":clean,
        "clipboard_clean":clipboard_clean})
    );
    drop(second);
    drop(keeper);
    assert!(reused, "a free booted device is reused");
    assert!(
        booted_before,
        "a released device stays booted, so a pooled open boots none"
    );
    assert!(clean, "the previous holder's container is erased");
    assert!(
        clipboard_clean,
        "the previous holder's pasteboard is cleared"
    );
    assert!(
        warm_ms < bound_ms,
        "pooled open {warm_ms} ms exceeds {bound_ms} ms at load {at:?}"
    );
}
