use super::*;

#[test]
#[ignore = "refuses a seeded endpoint after leasing a real simulator"]
fn failed_launch_releases_device_and_lease() {
    let name = format!("failed-{}", std::process::id());
    let root = std::env::temp_dir().join(format!("ex-ios-{name}"));
    fs::create_dir_all(&root).unwrap();
    let socket = root.join("occupied.sock");
    fs::write(&socket, "occupied endpoint").unwrap();
    let launched = Ios::launch_on(
        &name,
        &exact_apple_tool::root().join("apps/notes"),
        &root,
        || socket.clone(),
    );
    let error = launched
        .map(drop)
        .expect_err("the occupied endpoint refuses after leasing");
    assert!(
        error.contains(&socket.display().to_string()) && error.contains("already exists"),
        "{error}"
    );
    assert!(exact_apple_tool::simulator::leases(&root)
        .unwrap()
        .is_empty());
    assert!(!exact_session_host::lease::Registry::machine()
        .unwrap()
        .list()
        .unwrap()
        .iter()
        .any(|lease| lease.holder.session == name));
    fs::remove_dir_all(root).unwrap();
}

#[derive(Clone, Copy, Debug)]
enum Seed {
    None,
    Notes,
    Design,
    Identity,
}

fn launch(seed: Seed, id: &str, app: &Path, out: &Path) -> Result<Ios, String> {
    if matches!(seed, Seed::Design) && !app.join("app.forma").exists() {
        return Err("seed: a design file is required".into());
    }
    let mut source = app.to_path_buf();
    if matches!(seed, Seed::Notes) {
        source = exact_apple_tool::root().join("apps/notes");
    }
    if matches!(seed, Seed::Identity) {
        source = out.join(format!("{id}-{}", contract::Manifest::read(app)?.id));
        checked(exact_apple_tool::run(
            "cp",
            &[
                "-R".into(),
                app.display().to_string(),
                source.display().to_string(),
            ],
        ))?;
        let manifest = source.join("app.json");
        let mut json = contract::Manifest::read(&source)?.json;
        json["app"]["id"] = serde_json::json!("com.exact.fixed");
        fs::write(manifest, json.to_string()).map_err(|e| e.to_string())?;
    }
    Ios::launch(id, &source, out)
}

fn acceptance(seed: Seed, outside: &Path, out: &Path, hello: bool) -> Vec<String> {
    let mut failures = Vec::new();
    let mut products = Vec::new();
    for (app, text) in [
        (exact_apple_tool::root().join("apps/hello"), "Hello world"),
        (outside.to_path_buf(), "Outside resident"),
        (exact_apple_tool::root().join("apps/notes"), "Groceries"),
    ] {
        if text == "Hello world" && !hello {
            continue;
        }
        // The same session suffix makes identity depend on the manifest alone.
        let id = format!("resident-{}", std::process::id());
        let started = Instant::now();
        match launch(seed, &id, &app, out) {
            Err(e) => failures.push(format!("{text}: {e}")),
            Ok(mut host) => {
                let result = host.send(Record::Open("/".into()));
                if !matches!(result.result, Ok(Answered::Opened(Ok(_)))) {
                    failures.push(format!("{text}: {result:?}"));
                }
                if text == "Groceries" {
                    if let Ok(Answered::Requests(work)) = host.send(Record::Requests).result {
                        for work in work {
                            let answer = host.send(Record::Reply {
                                capability: work.capability,
                                reply: exact_session_host::Completion::Response {
                                    status: 200,
                                    headers: vec![],
                                    body: fs::read(app.join("data/notes.json")).unwrap(),
                                },
                            });
                            assert!(matches!(
                                answer.result,
                                Ok(Answered::Replied(exact_session_host::Verdict::Accepted))
                            ));
                        }
                    }
                }
                if text == "Outside resident" {
                    let read = host.send(Record::Texts("outside".into())).result;
                    if !matches!(&read, Ok(Answered::Texts(t)) if t == &[text]) {
                        failures.push(format!("{text}: texts {read:?}"));
                    }
                }
                assert!(host.send(Record::Revisions).result.is_ok());
                let shown: Vec<_> = host
                    .presentation
                    .as_array()
                    .unwrap()
                    .iter()
                    .flat_map(|row| row[2].as_array().unwrap())
                    .filter_map(Value::as_str)
                    .collect();
                if !shown.contains(&text) {
                    failures.push(format!("{text}: UIKit shows {shown:?}"));
                }
                let manifest = contract::Manifest::read(&app).unwrap();
                if !host
                    .product
                    .identifier
                    .contains(&format!(".{}.", manifest.id))
                {
                    failures.push(format!(
                        "identity: {} lacks {}",
                        host.product.identifier, manifest.id
                    ));
                }
                eprintln!(
                    "{seed:?} {text}: {shown:?}; {}; first Open {:.3}s",
                    host.product.identifier,
                    started.elapsed().as_secs_f64()
                );
                if !app.join("app.forma").exists() {
                    let before = host.at;
                    let refusal = host.send(Record::SetToken {
                        name: "ink".into(),
                        value: "#ffffff".into(),
                    });
                    let message = format!("{:?}", refusal.result);
                    if !message.contains("set-token")
                        || !message.contains("app.forma")
                        || !message.contains("add")
                        || host.at != before
                    {
                        failures.push(format!("missing design: {refusal:?}"));
                    }
                    assert!(host.send(Record::Relaunch).result.is_ok());
                }
                let product: build::Product =
                    serde_json::from_slice(&fs::read(out.join(&id).join("product.json")).unwrap())
                        .unwrap();
                // Keep each bundle after the next launch reuses its output directory.
                let kept = out.join(format!("kept-{}.app", products.len()));
                checked(exact_apple_tool::run(
                    "cp",
                    &[
                        "-R".into(),
                        product.bundle.display().to_string(),
                        kept.display().to_string(),
                    ],
                ))
                .unwrap();
                products.push(build::Product {
                    bundle: kept,
                    ..product
                });
            }
        }
    }
    if products.len() > 1 {
        let device = Simulator::named(&format!("identities-{}", std::process::id())).unwrap();
        let mut containers = std::collections::BTreeSet::new();
        for product in &products {
            device.install(product).unwrap();
        }
        for product in &products {
            containers.insert(device.documents(product).unwrap());
        }
        if containers.len() != products.len() {
            failures.push("identity: apps overwrite one another".into());
        }
    }
    failures
}

#[test]
#[ignore = "creates and deletes dedicated iOS simulators"]
fn resident_apps_and_three_launcher_seeds() {
    resident_check(true);
}

#[test]
#[ignore = "creates and deletes dedicated iOS simulators"]
fn resident_routed_fixture_and_three_launcher_seeds() {
    resident_check(false);
}

fn resident_check(hello: bool) {
    let out = std::env::temp_dir().join(format!("resident-apps-{}", std::process::id()));
    fs::create_dir_all(&out).unwrap();
    let outside = out.join("outside");
    fs::create_dir(&outside).unwrap();
    for name in ["app.contract", "app.json"] {
        fs::copy(
            exact_apple_tool::root().join("apps/hello").join(name),
            outside.join(name),
        )
        .unwrap();
    }
    // With hello, the outside app is hello's plain source, built without navigation; without
    // it, the routed fixture.
    let contract = match hello {
        true => "component Hello\n  view\n    text \"Outside resident\" testId=\"outside\"\n",
        false => "routes nav\n  home \"/\"\n  notfound\n\ncomponent Hello\n  view\n    main navigationKey=`${top(nav).id}` width=\"100%\" height=\"100%\"\n      text \"Outside resident\" testId=\"outside\"\n",
    };
    fs::write(outside.join("app.contract"), contract).unwrap();
    let manifest = outside.join("app.json");
    fs::write(
        &manifest,
        fs::read_to_string(&manifest)
            .unwrap()
            .replace("com.exact.hello", "com.exact.outside"),
    )
    .unwrap();
    let control = acceptance(Seed::None, &outside, &out.join("control"), hello);
    assert!(control.is_empty(), "{}", control.join("\n"));
    for seed in [Seed::Notes, Seed::Design, Seed::Identity] {
        let dir = out.join(format!("{seed:?}"));
        fs::create_dir_all(&dir).unwrap();
        let failures = acceptance(seed, &outside, &dir, hello);
        assert!(!failures.is_empty(), "{seed:?} escaped acceptance");
        eprintln!("seed {seed:?} refused: {}", failures.join("; "));
    }
    fs::remove_dir_all(out).unwrap();
}

#[test]
fn resident_caltrain_names_the_first_refusal_and_site() {
    let scratch = std::env::temp_dir().join(format!("resident-caltrain-{}", std::process::id()));
    let result = Ios::launch(
        "caltrain-check",
        &exact_apple_tool::root().join("apps/caltrain"),
        &scratch,
    );
    let refusal = result.err().expect("Caltrain needs an app-source carrier");
    eprintln!("{refusal}");
    assert!(refusal.contains("open ios com.exact.caltrain: app-source `"));
    assert!(
        refusal.contains("app.contract:") && refusal.contains("supply an iOS app-source carrier")
    );
    assert!(!scratch.exists(), "refusal creates no host resources");
}

#[test]
fn resident_missing_design_names_the_operation_token_and_fix() {
    let source = exact_apple_tool::root().join("apps/hello/app.contract");
    let error = design::prepare(Path::new("unused"), &source, None, "ink", "#ffffff").unwrap_err();
    assert!(
        error.contains("set-token ink")
            && error.contains("app.forma")
            && error.contains("add app.forma"),
        "{error}"
    );
}

#[test]
#[ignore = "run through dead_holder_reopens_the_same_session"]
fn crash_holder_child() {
    let out =
        PathBuf::from(std::env::var_os("EXACT_IOS_CRASH_DIR").expect("run the parent crash check"));
    let id = std::env::var("EXACT_IOS_CRASH_SESSION").unwrap();
    let mut host = Ios::launch(&id, &exact_apple_tool::root().join("apps/hello"), &out).unwrap();
    assert!(host.send(Record::Open("/".into())).result.is_ok());
    let marker = host
        .device
        .as_ref()
        .unwrap()
        .documents(&host.product)
        .unwrap()
        .join("dead-holder-data");
    fs::create_dir_all(marker.parent().unwrap()).unwrap();
    fs::write(&marker, "previous holder").unwrap();
    let identity = exact_session_host::lease::process_identity(host.pid as u32)
        .unwrap()
        .unwrap();
    fs::write(
        out.join("ready.next"),
        serde_json::json!({"device":host.device_id(),
        "socket":host.socket.to_str().unwrap(),"marker":marker,"pid":host.pid,"process":identity})
        .to_string(),
    )
    .unwrap();
    fs::rename(out.join("ready.next"), out.join("ready.json")).unwrap();
    loop {
        std::thread::park();
    }
}

#[test]
#[ignore = "kills its own holder process and reclaims its real simulator"]
fn dead_holder_reopens_the_same_session() {
    use std::{
        os::unix::fs::FileTypeExt,
        process::{Child, Command, Stdio},
    };
    struct ChildGuard {
        child: Child,
        socket: Option<PathBuf>,
    }
    impl Drop for ChildGuard {
        fn drop(&mut self) {
            if self.child.try_wait().unwrap().is_none() {
                let _ = self.child.kill();
            }
            let _ = self.child.wait();
            if let Some(path) = &self.socket {
                if fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_socket()) {
                    let _ = fs::remove_file(path);
                }
            }
        }
    }
    let app = exact_apple_tool::root().join("apps/hello");
    let id = format!("crash-{}", std::process::id());
    let out = exact_apple_tool::root().join(format!(
        "target/reclaim-{}-{}",
        std::process::id(),
        exact_session_host::lease::now_ms()
    ));
    fs::create_dir_all(&out).unwrap();
    let _keeper = Ios::launch(&format!("keep-{}", std::process::id()), &app, &out).unwrap();
    let child = Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "resident_tests::crash_holder_child"])
        .env("EXACT_IOS_CRASH_DIR", &out)
        .env("EXACT_IOS_CRASH_SESSION", &id)
        .stdout(Stdio::null())
        .stderr(fs::File::create(out.join("child.log")).unwrap())
        .spawn()
        .unwrap();
    let mut child = ChildGuard {
        child,
        socket: None,
    };
    let until = Instant::now() + Duration::from_secs(180);
    let ready: Value = loop {
        if let Ok(bytes) = fs::read(out.join("ready.json")) {
            break serde_json::from_slice(&bytes).unwrap();
        }
        assert!(
            Instant::now() < until,
            "holder did not become ready; inspect child.log"
        );
        assert!(
            child.child.try_wait().unwrap().is_none(),
            "holder exited; inspect child.log"
        );
        std::thread::sleep(Duration::from_millis(20));
    };
    let path = PathBuf::from(ready["socket"].as_str().unwrap());
    assert!(path
        .to_string_lossy()
        .starts_with(&format!("/tmp/ex3-ios-{id}")));
    child.socket = Some(path);
    child.child.kill().unwrap();
    child.child.wait().unwrap();
    let mut next = Ios::launch(&id, &app, &out).unwrap();
    assert_ne!(&next.socket, child.socket.as_ref().unwrap());
    assert_eq!(next.device_id(), ready["device"].as_str());
    assert!(next.send(Record::Open("/".into())).result.is_ok());
    assert!(!Path::new(ready["marker"].as_str().unwrap()).exists());
    assert_ne!(
        exact_session_host::lease::process_identity(ready["pid"].as_u64().unwrap() as u32)
            .unwrap()
            .as_deref(),
        ready["process"].as_str()
    );
}

#[test]
#[ignore = "seeds a real file reset failure on the simulator"]
fn seeded_failed_reset_leaves_the_live_app_and_journal() {
    let name = format!("reset-{}", std::process::id());
    let root = std::env::temp_dir().join(format!("ex-ios-{name}"));
    let mut host = Ios::launch(&name, &exact_apple_tool::root().join("apps/notes"), &root).unwrap();
    assert!(matches!(
        host.send(Record::Open("/nowhere".into())).result,
        Ok(Answered::Opened(Ok(_)))
    ));
    let before = host.send(Record::Url);
    let pid = host.pid;
    let journal = host.journal.clone();
    let design = host.lease.with_file_name("source").join("app.forma");
    let saved = design.with_extension("saved");
    fs::rename(&design, &saved).unwrap();
    fs::create_dir(&design).unwrap();

    let refused = host.send(Record::Relaunch);
    fs::remove_dir(&design).unwrap();
    fs::rename(&saved, &design).unwrap();
    assert!(refused.result.is_err(), "{refused:?}");
    assert_eq!(host.journal, journal);
    assert_eq!(host.pid, pid, "failed reset replaced the live process");
    assert_eq!(
        serde_json::to_value(host.send(Record::Url)).unwrap(),
        serde_json::to_value(before).unwrap()
    );
    fs::remove_file(&host.socket).unwrap();
    fs::create_dir(&host.socket).unwrap();
    let refused = host.send(Record::Relaunch);
    fs::remove_dir(&host.socket).unwrap();
    assert!(refused.result.is_err(), "{refused:?}");
    assert_eq!(refused.at, Revisions::default());
    assert!(host.journal.is_empty());
    assert_eq!(host.pid, 0);
    assert!(host.stream.is_none());
    assert!(host.send(Record::Relaunch).result.is_ok());
    assert!(host.send(Record::Open("/".into())).result.is_ok());
    host.send(Record::Close).result.unwrap();
    fs::remove_dir_all(root).unwrap();
}
