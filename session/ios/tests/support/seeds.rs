use super::*;
use exact_session_host_conformance::conform_with;
#[path = "witness.rs"]
mod witnesses;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Seed {
    None,
    EngineInput,
    SceneTexts,
    KeepsContainer,
    LeavesDevice,
}
struct Audited {
    host: Ios,
    seed: Seed,
    marker: PathBuf,
    faults: Vec<&'static str>,
}
fn devices() -> String {
    checked(exact_apple_tool::run(
        "xcrun",
        &exact_apple_tool::strings(&["simctl", "list", "devices", "-j"]),
    ))
    .unwrap()
}
impl Host for Audited {
    fn about(&self) -> &About {
        self.host.about()
    }
    fn send(&mut self, record: Record) -> Answer {
        let closing = record == Record::Close;
        let restarting = record == Record::Relaunch;
        if restarting {
            let active = self.host.active.as_ref().unwrap_or(&self.host.product);
            let documents = self
                .host
                .device
                .as_ref()
                .unwrap()
                .documents(active)
                .unwrap();
            fs::create_dir_all(&documents).unwrap();
            self.marker = documents.join("container-sentinel");
            fs::write(&self.marker, "the launched container").unwrap();
        }
        let id = self.host.device_id().unwrap_or("").to_string();
        let answer = if self.seed == Seed::KeepsContainer && restarting {
            let device = self.host.device.as_mut().unwrap();
            device.stop(self.host.pid).unwrap();
            self.host.pid = 0;
            self.host.stream = None;
            fs::remove_file(&self.host.socket).unwrap();
            self.host.start().unwrap();
            self.host.at = Revisions::default();
            Answer {
                at: self.host.at,
                result: Ok(Answered::Relaunched),
            }
        } else if self.seed == Seed::LeavesDevice && closing {
            Answer {
                at: self.host.at,
                result: Ok(Answered::Closed),
            }
        } else {
            self.host.send(record)
        };
        if let Err(d) = &answer.result {
            if d.message.contains("platform-path") {
                self.faults.push("platform-path")
            }
            if d.message.contains("platform-tree") {
                self.faults.push("platform-tree")
            }
        }
        if restarting && self.marker.exists() {
            self.faults.push("container survives relaunch")
        }
        if closing && devices().contains(&id) {
            self.faults.push("device survives close")
        }
        answer
    }
}
fn qualify(seed: Seed) -> (Vec<String>, Vec<&'static str>) {
    let session = format!("seed-{:?}-{}", seed, std::process::id());
    let root = PathBuf::from(format!("/tmp/ex-ios-seed-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let app = exact_apple_tool::root().join("apps/notes");
    let mut host = Ios::launch(&session, &app, &root).unwrap();
    let leases = exact_apple_tool::simulator::leases(&root).unwrap();
    assert!(leases
        .iter()
        .any(|l| l["holder"] == session && l["expires"].as_u64().unwrap() > 0));
    if matches!(seed, Seed::EngineInput | Seed::SceneTexts) {
        host.device.as_mut().unwrap().stop(host.pid).unwrap();
        host.pid = 0;
        host.stream = None;
        fs::remove_file(&host.socket).unwrap();
        host.start_with(if seed == Seed::EngineInput {
            "engine-input"
        } else {
            "scene-texts"
        })
        .unwrap();
    }
    let documents = host
        .device
        .as_ref()
        .unwrap()
        .documents(&host.product)
        .unwrap();
    fs::create_dir_all(&documents).unwrap();
    let marker = documents.join("container-sentinel");
    fs::write(&marker, "must not survive").unwrap();
    let witness_dir = host.lease.parent().unwrap().to_path_buf();
    let mut witness = || witnesses::total(&witness_dir);
    let mut audited = Audited {
        host,
        seed,
        marker,
        faults: vec![],
    };
    let report = conform_with(
        &mut audited,
        &app,
        &root.join(format!("{seed:?}")),
        Some(&mut witness),
    )
    .unwrap();
    let failures = report
        .failures
        .iter()
        .map(|f| format!("{}: {}: {}", f.step, f.what, f.host))
        .collect();
    let faults = audited.faults.clone();
    let id = audited.host.device_id().map(str::to_owned);
    drop(audited);
    if let Some(id) = id {
        assert!(
            !devices().contains(&id),
            "drop must remove even a seeded device"
        )
    }
    fs::remove_dir_all(root).unwrap();
    (failures, faults)
}
#[test]
#[ignore = "creates and deletes its own iOS simulator"]
fn carrier_lifecycle_control_and_four_seeds() {
    let mut control = None;
    for seed in [
        Seed::None,
        Seed::EngineInput,
        Seed::SceneTexts,
        Seed::KeepsContainer,
        Seed::LeavesDevice,
    ] {
        let (failures, faults) = qualify(seed);
        eprintln!(
            "{seed:?}: {} conformance failures, lifecycle {faults:?}",
            failures.len()
        );
        match seed {
            Seed::None => control = Some((failures, faults)),
            Seed::EngineInput => assert!(
                failures.iter().any(|f| f.contains(": witness:")),
                "{failures:?}"
            ),
            Seed::SceneTexts => assert!(
                !failures.is_empty() && faults.contains(&"platform-tree"),
                "{failures:?}"
            ),
            Seed::KeepsContainer => assert!(faults.contains(&"container survives relaunch")),
            Seed::LeavesDevice => assert!(faults.contains(&"device survives close")),
        }
    }
    let (failures, faults) = control.unwrap();
    assert!(
        failures.is_empty() && faults.is_empty(),
        "{failures:?} {faults:?}"
    );
}

#[path = "tokens.rs"]
mod tokens;
