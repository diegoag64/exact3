use super::*;
use exact_apple_tool::calls_wire::AppCallRequest;
use exact_engine_api::Cause;

pub(super) struct Scratch(pub(super) PathBuf, pub(super) exact_session::CarrierStarts);

impl Scratch {
    pub(super) fn new() -> Self {
        Self::at(Path::new("/tmp").join(format!(
            "ex-ios-home-{}-{}",
            std::process::id(),
            exact_session_host::lease::now_ms()
        )))
    }

    pub(super) fn at(path: PathBuf) -> Self {
        #[cfg(debug_assertions)]
        let starts = exact_session::CarrierStarts::counting();
        #[cfg(not(debug_assertions))]
        let starts = exact_session::CarrierStarts::default();
        Self(path, starts)
    }

    fn launch(&self, app: &str) -> Result<Ios, String> {
        let source = exact_apple_tool::root().join("apps").join(app);
        let staged = stage_app(&source, self.0.join("app"));
        self.launch_from(app, &staged)
    }

    pub(super) fn launch_from(&self, id: &str, app: &Path) -> Result<Ios, String> {
        Ios::launch_on(id, app, &self.0, true, self.1.clone(), || {
            self.0.join("host.sock")
        })
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
#[ignore = "opens Caltrain on a dedicated iOS simulator"]
fn resident_caltrain_home() {
    let root = exact_apple_tool::root();
    let source = root.join("apps/caltrain");
    // Keep data/Cargo.toml at the same depth so its runner path still reaches the workspace.
    let staged = Scratch::at(root.join(format!(
        "target/session-ios-caltrain-home-{}",
        std::process::id()
    )));
    let app = stage_app(&source, staged.0.clone());
    let entries = |path: &Path| {
        fs::read_dir(path)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect::<std::collections::BTreeSet<_>>()
    };
    let before = entries(&source);
    let before_in_place = entries(&app);
    let scratch = Scratch::new();
    let launched = scratch.launch_from("caltrain", &app);
    assert_eq!(
        entries(&source),
        before,
        "Caltrain checkout changed during launch"
    );
    let mut host = match launched {
        Ok(host) => host,
        Err(refusal) => {
            assert!(
                !scratch.0.join("caltrain/lease.json").exists(),
                "a refused launch keeps a lease: {refusal}"
            );
            assert!(
                app.join(".exact/carrier").is_dir(),
                "Caltrain carrier did not reach its staged app: {refusal}"
            );
            assert_ne!(
                entries(&app),
                before_in_place,
                "the in-place carrier write must be visible to the checkout check"
            );
            panic!("launch Caltrain: {refusal}");
        }
    };
    let opened = host.send(Record::Open("/".into()));
    assert!(
        matches!(opened.result, Ok(Answered::Opened(Ok(ref url))) if url == "/"),
        "{opened:?}"
    );
    let shown = host.send(Record::Texts(String::new()));
    assert!(
        matches!(shown.result, Ok(Answered::Texts(ref texts)) if texts.iter().any(|s| s == "Mountain View")),
        "awaited UIKit Home: {shown:?}"
    );
    // The Home heading reads the station resource. The nearby resource has its own delivery.
    let station = host.send(Record::Texts("station-name".into()));
    assert!(
        matches!(station.result, Ok(Answered::Texts(ref texts)) if texts == &["Mountain View"]),
        "awaited UIKit station name: {station:?}"
    );
    let observed = host
        .call_exchange(AppCallRequest::Inspect)
        .unwrap()
        .inspection
        .unwrap();
    let calls = observed.calls;
    let turns = observed.turns;
    let call = |source: &str| {
        calls
            .iter()
            .find(|c| c.source == source && c.settled.as_deref() == Some("answered"))
            .unwrap_or_else(|| panic!("{source} was not answered: {calls:?}"))
    };
    let location = call("defaultLocation");
    let nearest = call("nearest");
    assert_eq!(location.target, "location");
    assert_eq!(nearest.target, "nearby");
    let opening = turns
        .iter()
        .find(|t| {
            matches!(&t.cause, Cause::Open(url) if url == "/")
                && t.released.contains(&location.ticket)
        })
        .expect("Open releases defaultLocation");
    assert!(!opening.released.contains(&nearest.ticket));
    let location_answer = turns
        .iter()
        .find(|t| t.cause == Cause::Deliver(location.ticket))
        .expect("defaultLocation needs a separate delivery turn");
    assert!(location_answer.index > opening.index);
    assert_eq!(
        location_answer.verdict,
        exact_session_host::Verdict::Accepted
    );
    assert!(location_answer.released.contains(&nearest.ticket));
    assert!(turns.iter().any(|t| {
        t.index > location_answer.index
            && t.cause == Cause::Deliver(nearest.ticket)
            && t.writes.iter().any(|w| w.slot == "nearby")
    }));
    assert_eq!(
        entries(&source),
        before,
        "Caltrain checkout changed during Home"
    );
}

#[cfg(debug_assertions)]
fn no_carrier(starts: &exact_session::CarrierStarts) -> Result<(), String> {
    match starts.count() {
        0 => Ok(()),
        count => Err(format!("Hello observed {count} app-source carrier starts")),
    }
}

#[cfg(debug_assertions)]
fn seed_exited_carrier(scratch: &Scratch) {
    use exact_engine_api::{Call, Reply};
    use std::process::Command;

    let exited = scratch.0.join("exited");
    let marker = exited.clone();
    let mut channel = exact_session::CarrierChannel::with_starts(
        Box::new(move || {
            let mut command = Command::new("/bin/sh");
            command
                .args([
                    "-c",
                    r#"IFS= read -r request || exit 4; (exit 3) & wait "$!"; [ "$?" = 3 ] && : > "$1""#,
                    "carrier-seed",
                ])
                .arg(&marker);
            command
        }),
        scratch.1.clone(),
    );
    let capability = serde_json::from_value(serde_json::json!({
        "session": 1, "generation": 1, "owner": 0, "ticket": 1, "kind": "OneShot"
    }))
    .unwrap();
    assert!(channel
        .ask(Call {
            capability,
            target: "first".into(),
            source: "greet".into(),
            args: exact_plan::Value::list(vec![exact_plan::Value::from("Terminate")]).to_bytes(),
        })
        .is_empty());
    let replies = channel.receive(Duration::from_secs(5));
    assert!(
        matches!(replies.as_slice(), [(_, Reply::Called(Err(_)))]),
        "{replies:?}"
    );
    assert!(
        exited.is_file(),
        "the carrier grandchild must exit before counting"
    );
}

#[test]
#[ignore = "opens Hello on a pooled iOS simulator and counts its carrier starts"]
fn resident_hello_starts_no_carrier() {
    let scratch = Scratch::new();
    let mut host = scratch.launch("hello").expect("launch Hello");
    let opened = host.send(Record::Open("/".into()));
    assert!(
        matches!(opened.result, Ok(Answered::Opened(Ok(_)))),
        "{opened:?}"
    );
    let shown = host.send(Record::Texts(String::new()));
    assert!(
        matches!(shown.result, Ok(Answered::Texts(ref texts)) if texts.iter().any(|s| s == "Hello world")),
        "{shown:?}"
    );
    #[cfg(debug_assertions)]
    {
        no_carrier(&scratch.1).unwrap();
        eprintln!(
            "Hello observed {} app-source carrier starts",
            scratch.1.count()
        );
        seed_exited_carrier(&scratch);
        assert_eq!(
            no_carrier(&scratch.1).unwrap_err(),
            "Hello observed 1 app-source carrier starts"
        );
    }

    let device = host.device_id().unwrap().to_string();
    assert!(matches!(
        host.send(Record::Close).result,
        Ok(Answered::Closed)
    ));
    let devices = checked(exact_apple_tool::run(
        "xcrun",
        &exact_apple_tool::strings(&["simctl", "list", "devices", "-j"]),
    ))
    .unwrap();
    assert!(
        !devices.contains(&device),
        "the dedicated simulator survived close"
    );
}
