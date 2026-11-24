#[path = "../navigation_forms/observer.rs"]
mod observer;

use exact_apple_tool::{
    build::{self, Options, Product},
    root,
    simulator::{self, simctl},
    Result,
};
use std::path::Path;

#[test]
#[ignore = "builds status fixtures and reads their transitions on an owned simulator"]
fn status_announcements_follow_accessibility_exposure() -> Result<()> {
    super::hourly::catalogue(true)?;
    let out = root()
        .join("target/status-observer")
        .join(std::process::id().to_string());
    let fixtures = status_products(&out)?;
    let pin = simulator::pin();
    eprintln!("{}", pin.validate(&simctl(simulator::INVENTORY_ARGS)?)?);
    let id = simctl(&[
        "create",
        &format!("exact3-status-{}", std::process::id()),
        pin.device_type,
        pin.runtime,
    ])?;
    let result = (|| {
        simctl(&["boot", &id])?;
        simctl(&["bootstatus", &id, "-b"])?;
        for (_, product) in &fixtures {
            observer::install(&id, &product.bundle)?;
        }
        let profiles = fixtures
            .iter()
            .map(|(name, product)| (*name, product.identifier.as_str(), None))
            .chain([
                (
                    "status-seed",
                    fixtures[1].1.identifier.as_str(),
                    Some("status-posts-every-revision"),
                ),
                (
                    "status-hidden-seed",
                    fixtures[0].1.identifier.as_str(),
                    Some("status-ignores-exposure"),
                ),
            ]);
        let mut swift = include_str!("Status.swift").to_owned();
        swift.push_str(
            "\nprivate let profiles: [(name: String, identifier: String, seed: String?)] = [\n",
        );
        for (name, identifier, seed) in profiles {
            let seed = seed.map_or_else(|| "nil".into(), |seed| format!("{seed:?}"));
            swift.push_str(&format!("    ({name:?}, {identifier:?}, {seed}),\n"));
        }
        swift.push_str("]\n");
        let log = observer::observe(&id, &out.join("observation"), &swift, "STATUS ")?;
        status_receipts(&id, &log)
    })();
    let cleanup = simulator::dispose(&id);
    result.and(cleanup)
}

fn status_products(out: &Path) -> Result<Vec<(&'static str, Product)>> {
    use std::fs;
    let cases = [
        ("status-small", 8, true),
        ("status-large", 256, true),
        ("status-release", 8, false),
    ];
    cases
        .into_iter()
        .map(|(name, retained, development)| {
            let dir = out.join(name);
            fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let manifest = serde_json::json!({
                "app": {"id": "org.exact.status", "name": "Status"},
                "host": {"ios": {"minimumOS": "17.0"}}
            });
            fs::write(dir.join("app.json"), manifest.to_string()).map_err(|e| e.to_string())?;
            let mut source = include_str!("status.contract").to_owned();
            source += &format!(
                "      for row in range({retained}) key=row\n        box width=0 height=0\n"
            );
            let path = dir.join("app.contract");
            fs::write(&path, source).map_err(|e| e.to_string())?;
            let options = Options {
                simulator: true,
                development,
                reference: false,
            };
            Ok((name, build::build_app_from(options, name, &path)?))
        })
        .collect()
}

fn status_receipts(device: &str, log: &str) -> Result<()> {
    let native = simctl(&[
        "spawn",
        device,
        "log",
        "show",
        "--last",
        "10m",
        "--style",
        "compact",
        "--predicate",
        "eventMessage BEGINSWITH \"Exact status \"",
    ])?;
    let mut cold_candidates = Vec::new();
    for name in [
        "status-small",
        "status-large",
        "status-release",
        "status-seed",
        "status-hidden-seed",
    ] {
        let prefix = format!("STATUS {name} ");
        let token = log
            .lines()
            .find_map(|line| line.trim_start().strip_prefix(&prefix))
            .and_then(|line| line.split_whitespace().next())
            .ok_or_else(|| format!("missing outside status transition result for {name}"))?;
        let marker = format!("Exact status {token} ");
        let rows: Vec<_> = native
            .lines()
            .filter_map(|line| line.split_once(&marker).map(|(_, tail)| tail))
            .collect();
        let posts = status_posts(&rows, name != "status-release");
        let work = status_law(&rows);
        match name {
            "status-release" => {
                posts?;
                if rows.iter().any(|row| row.starts_with("work ")) {
                    return Err("release included development status work receipts".into());
                }
            }
            "status-seed"
                if work
                    .as_ref()
                    .is_err_and(|error| error.starts_with("candidate work"))
                    && posts
                        .as_ref()
                        .is_err_and(|error| error.starts_with("unrelated posted")) =>
            {
                eprintln!(
                    "STATUS seed refused: {}; {}",
                    work.unwrap_err(),
                    posts.unwrap_err()
                );
            }
            "status-seed" => {
                return Err(format!(
                    "every-revision seed was not refused for excess work and posts: {rows:?}"
                )
                .into())
            }
            "status-hidden-seed" => {
                work?;
                match posts {
                    Err(error)
                        if error == "hidden-mount posted [\"First status\"], expected []" =>
                    {
                        eprintln!("STATUS exposure seed refused: {error}");
                    }
                    _ => {
                        return Err(format!(
                            "exposure seed did not announce the hidden mount: {rows:?}"
                        )
                        .into())
                    }
                }
            }
            _ => {
                cold_candidates.push(work?);
                posts?;
            }
        }
        eprintln!("STATUS {name} receipts: {rows:?}");
    }
    if cold_candidates.len() != 2 || cold_candidates[1] < 8 * cold_candidates[0] {
        return Err(format!(
            "status fixtures must differ eightfold in mounted candidates: {cold_candidates:?}"
        )
        .into());
    }
    Ok(())
}

fn status_posts(rows: &[&str], observed: bool) -> std::result::Result<(), String> {
    let expected: [(&str, &[&str]); 9] = [
        ("initial", &[]),
        ("mount", &["First status"]),
        ("unrelated", &[]),
        ("change", &["Second status"]),
        ("remove", &[]),
        ("conceal", &[]),
        ("hidden-mount", &[]),
        ("hidden-change", &[]),
        ("reveal", &["Second status"]),
    ];
    let phases: Vec<_> = rows
        .iter()
        .filter_map(|row| row.strip_prefix("phase "))
        .collect();
    if phases != expected.map(|(phase, _)| phase) {
        return Err(format!(
            "expected status transition markers, got {phases:?}"
        ));
    }
    let mut phases = rows.split(|row| row.starts_with("phase "));
    if phases.next().is_some_and(|before| !before.is_empty()) {
        return Err("status receipts preceded the initial phase".into());
    }
    for ((phase, posts), receipts) in expected.into_iter().zip(phases) {
        let expected = if observed { posts } else { &[] };
        let actual: Vec<_> = receipts
            .iter()
            .filter_map(|row| row.strip_prefix("post "))
            .collect();
        if actual != expected {
            return Err(format!("{phase} posted {actual:?}, expected {expected:?}"));
        }
    }
    Ok(())
}

fn status_law(rows: &[&str]) -> std::result::Result<usize, String> {
    let mut cold = None;
    let mut attempts = 0;
    let mut ordinary = [0, 0];
    let mut phase = "";
    for row in rows {
        if let Some(next) = row.strip_prefix("phase ") {
            phase = next;
        }
        let Some(work) = row.strip_prefix("work ") else {
            continue;
        };
        let dimensions: Vec<usize> = work
            .split_whitespace()
            .map(|field| field.parse::<usize>().map_err(|error| error.to_string()))
            .collect::<std::result::Result<_, _>>()?;
        let [input, before_scope, before, after_scope, after] = dimensions.as_slice() else {
            return Err(format!(
                "expected five status work counts, got {dimensions:?}"
            ));
        };
        for (visits, scope) in [(before, before_scope), (after, after_scope)] {
            if *visits > input.saturating_add(*scope) {
                return Err(format!(
                    "candidate work {visits} exceeds {input} input rows and {scope} scoped nodes"
                ));
            }
        }
        attempts += 1;
        cold.get_or_insert(*after);
        match phase {
            "unrelated" => ordinary[0] += before + after,
            "change" => ordinary[1] += before + after,
            _ => {}
        }
    }
    if attempts < 9 || cold.unwrap_or(0) == 0 {
        return Err(format!(
            "expected a cold mount and eight accepted changes, got {attempts} attempts"
        ));
    }
    if ordinary != [2, 2] {
        return Err(format!("candidate work for the unrelated and text-only edits was {ordinary:?}, expected two visits each"));
    }
    Ok(cold.unwrap())
}

#[test]
fn status_receipt_requires_real_posts_and_changed_candidate_work() {
    let rows = [
        "phase initial",
        "work 9 0 4 0 4",
        "phase mount",
        "work 3 0 2 0 2",
        "post First status",
        "phase unrelated",
        "work 1 0 1 0 1",
        "phase change",
        "work 1 0 1 0 1",
        "post Second status",
        "phase remove",
        "work 1 0 1 0 1",
        "phase conceal",
        "work 1 0 1 0 1",
        "phase hidden-mount",
        "work 1 0 1 0 1",
        "phase hidden-change",
        "work 1 0 1 0 1",
        "phase reveal",
        "work 1 0 1 0 1",
        "post Second status",
    ];
    status_posts(&rows, true).unwrap();
    let mut silent_mount = rows;
    silent_mount[4] = "work 0 0 0 0 0";
    assert_eq!(
        status_posts(&silent_mount, true).unwrap_err(),
        "mount posted [], expected [\"First status\"]"
    );
    status_law(&rows).unwrap();
    for work in ["work 1 0 8 0 1", "work 1 0 1 0 8"] {
        assert_eq!(
            status_law(&[&rows[..], &[work]].concat()).unwrap_err(),
            "candidate work 8 exceeds 1 input rows and 0 scoped nodes"
        );
    }
}
