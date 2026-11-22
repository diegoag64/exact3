use super::{build, fs, hourly, root, Options, Product, Result, Simulator};
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    time::{Duration, Instant, SystemTime},
};

#[allow(dead_code)]
#[path = "../carrier/server.rs"]
mod http;

fn invocation_name() -> String {
    let stamp = SystemTime::UNIX_EPOCH
        .elapsed()
        .expect("read the fixture creation time");
    format!(
        "navigation-late-scroll-{}-{}",
        std::process::id(),
        stamp.as_nanos()
    )
}

fn stage_source(app: &str, server_origin: &str) -> Result<PathBuf> {
    let target = root().join("target");
    fs::create_dir_all(&target).map_err(|e| e.to_string())?;
    let source = target.join(app);
    fs::create_dir(&source).map_err(|e| format!("stage fixture {app}: {e}"))?;
    fs::copy(
        root().join("apps/apple-navigation/app.json"),
        source.join("app.json"),
    )
    .map_err(|e| e.to_string())?;
    let path = source.join("app.contract");
    let template = include_str!("late_scroll.contract");
    let origin = "http://127.0.0.1:1";
    assert_eq!(template.matches(origin).count(), 1);
    fs::write(&path, template.replace(origin, server_origin)).map_err(|e| e.to_string())?;
    Ok(path)
}

#[test]
fn late_scroll_sources_keep_each_invocations_http_origin() -> Result<()> {
    let a = http::Server::new();
    let b = http::Server::new();
    let first_name = invocation_name();
    let first = stage_source(&first_name, &a.origin)?;
    let second = stage_source(&invocation_name(), &b.origin)?;
    assert_ne!(
        first, second,
        "simulator invocations share a fixture source"
    );
    let duplicate = stage_source(&first_name, &b.origin).unwrap_err();
    assert!(duplicate.to_string().starts_with("stage fixture"));
    for (path, server) in [(first, a), (second, b)] {
        let contents = fs::read_to_string(&path).map_err(|e| e.to_string())?;
        assert!(contents.contains(&server.origin));
        fs::remove_dir_all(path.parent().expect("a staged source directory"))
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[test]
#[ignore = "reads late and retired scroll views on an owned simulator"]
fn navigation_follows_a_scroller_only_while_it_is_mounted() -> Result<()> {
    hourly::catalogue(true)?;
    let app = invocation_name();
    let mut server = http::Server::new();
    let path = stage_source(&app, &server.origin)?;
    let product = |development| {
        build::build_app_from(
            Options {
                simulator: true,
                development,
                reference: false,
            },
            &app,
            &path,
        )
    };
    let products = [
        (
            product(true)?,
            &[
                "control",
                "chrome-scroll",
                "late-scroll-covered-first-frame",
                "late-scroll-empty-first-frame",
                "late-scroll-eager-tab",
            ][..],
        ),
        (product(false)?, &["release"][..]),
    ];
    let mut device = Simulator::named(&app)?;
    let result = (|| -> Result<()> {
        let mut findings = Vec::new();
        for (product, seeds) in products {
            device.install(&product)?;
            for &seed in seeds {
                let requests = server.received.len();
                let row = read(&mut device, &product, &mut server, seed)?;
                let requests = server.received.len() - requests;
                eprintln!("{seed}: {requests} HTTP requests, {row}");
                let failures = row["failures"].as_array().ok_or("missing scroll checks")?;
                let first_frame = &row["firstFrame"];
                let empty = seed == "late-scroll-empty-first-frame";
                let covered = seed == "late-scroll-covered-first-frame";
                let eager_tab = seed == "late-scroll-eager-tab";
                let completed = row["comparisons"] == 34
                    && first_frame["revision"] == 1
                    && first_frame["containsLoadingLabel"] == !empty
                    && first_frame["loadingVisible"] == !(empty || covered)
                    && row["geometry"][0]["controllers"] == if eager_tab { 2 } else { 1 }
                    && row["geometry"]
                        .as_array()
                        .is_some_and(|rows| rows.len() == 10)
                    && requests == 4
                    && !server.contacted();
                let expected: &[&str] = match seed {
                    "chrome-scroll" => &[
                        "stage 1 follows mounted document scroller",
                        "stage 2 scrolling collapses the large title",
                        "stage 6 follows mounted document scroller",
                        "stage 9 follows mounted document scroller",
                    ],
                    "late-scroll-covered-first-frame" | "late-scroll-empty-first-frame" => {
                        &["stage 0 first presented revision shows the loading label in its route"]
                    }
                    "late-scroll-eager-tab" => &["stage 0 unvisited tab has no page controller"],
                    _ => &[],
                };
                let accepted = failures.len() == expected.len()
                    && failures.iter().zip(expected).all(|(failure, prefix)| {
                        failure
                            .as_str()
                            .is_some_and(|message| message.starts_with(prefix))
                    });
                if !completed || !accepted {
                    findings.push(format!("{seed}: {row}"));
                }
            }
        }
        if findings.is_empty() {
            Ok(())
        } else {
            Err(findings.join("\n").into())
        }
    })();
    let deleted = device.delete();
    result?;
    deleted
}

fn read(
    device: &mut Simulator,
    product: &Product,
    server: &mut http::Server,
    seed: &str,
) -> Result<Value> {
    let documents = device.documents(product)?;
    let result = documents.join("navigation.json");
    let checkpoints = [
        (0, "/page/home/0"),
        (3, "/page/home/1"),
        (5, "/page/detail/1"),
        (8, "/page/other/1"),
    ];
    let _ = fs::remove_file(&result);
    for (stage, _) in checkpoints {
        let _ = fs::remove_file(documents.join(format!("late-scroll-{stage}")));
    }
    let pid = device.start(
        product,
        &[
            "--navigation-suite",
            "--late-navigation-scroll",
            "yes",
            "--applier-seed",
            seed,
        ],
    )?;
    let mut reload = None;
    for (stage, path) in checkpoints {
        let ready = documents.join(format!("late-scroll-{stage}"));
        let deadline = Instant::now() + Duration::from_secs(12);
        while !ready.is_file() && !result.is_file() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        if !ready.is_file() {
            break;
        }
        let mut socket = server.accept(path);
        if stage == 3 {
            reload = Some(socket);
        } else {
            http::Server::answer(&mut socket, 200, br#"{"label":"Document ready"}"#);
            if stage == 5 {
                http::Server::aborted(&mut reload.take().expect("the reload was in flight"));
            }
        }
    }
    let row = device.tree_in(&documents, "navigation.json", pid);
    device.stop(pid)?;
    row
}

#[test]
fn an_impossible_literal_navigation_scroll_is_a_build_diagnostic() {
    let source = include_str!("late_scroll.contract");
    contract::compile(source).unwrap();
    let original = r#"navigationScroll="body""#;
    assert_eq!(source.matches(original).count(), 1);
    let error =
        contract::compile(&source.replace(original, r#"navigationScroll="missing""#)).unwrap_err();
    assert_eq!(error.id, "lower-route-scroll");
    assert!(
        error.message.contains(r#"navigationScroll="missing""#),
        "{error}"
    );
}
