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

fn memory(device: &str, out: &Path) -> u64 {
    use std::{collections::BTreeSet, process::Command};
    let output = Command::new("ps")
        .args(["-axo", "pid,ppid,command"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    let rows: Vec<_> = text
        .lines()
        .skip(1)
        .map(|line| {
            let mut words = line.split_whitespace();
            let pid: u32 = words.next().unwrap().parse().unwrap();
            let parent: u32 = words.next().unwrap().parse().unwrap();
            (pid, parent, words.collect::<Vec<_>>().join(" "))
        })
        .collect();
    let mut ids: BTreeSet<_> = rows
        .iter()
        .filter(|(_, _, c)| c.starts_with("launchd_sim ") && c.contains(device))
        .map(|(pid, _, _)| *pid)
        .collect();
    assert_eq!(ids.len(), 1);
    loop {
        let next: BTreeSet<_> = rows
            .iter()
            .filter(|(_, p, _)| ids.contains(p))
            .map(|(p, _, _)| *p)
            .chain(ids.iter().copied())
            .collect();
        if next == ids {
            break;
        }
        ids = next;
    }
    let file = out.join("footprint.json");
    let output = Command::new("footprint")
        .args(["--noCategories", "-f", "bytes", "-j"])
        .arg(&file)
        .args(ids.iter().map(u32::to_string))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: Value = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
    assert!(value["errors"].as_array().unwrap().is_empty(), "{value}");
    value["total footprint"].as_u64().unwrap()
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
    let found = list["devices"]
        .as_object()
        .unwrap()
        .values()
        .flat_map(|rows| rows.as_array().unwrap())
        .find(|row| row["udid"] == device);
    found.expect("the leased device is listed")["state"]
        .as_str()
        .unwrap()
        .into()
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
    let app = root.join("apps/hello");
    let prefix = format!("pool-{}", std::process::id());
    let (keeper, cold) = launch(&format!("{prefix}-keeper"), &app, &out.join("keeper"));
    let footprint = memory(keeper.device_id().unwrap(), &out);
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
        "device_footprint_bytes":footprint,"clipboard_clean":clipboard_clean})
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
