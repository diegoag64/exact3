use super::{build, fs, hourly, read_navigation, root, Options, Result, Simulator};
use serde_json::Value;

// Each created scroll writes once. Retained scrolls write once only when their
// route's effective policy changes. This budget includes all publications
// between settled checkpoints, including viewport feedback and retries.
// A retained scroll returning to automatic insets rebases its origin at most once.
#[test]
#[ignore = "counts UIKit policy writes on an owned simulator"]
fn scroll_inset_writes_follow_fit_and_route_bar_presence() -> Result<()> {
    hourly::catalogue(true)?;
    let source = root().join("target/navigation-inset-work");
    fs::create_dir_all(&source).map_err(|error| error.to_string())?;
    fs::copy(
        root().join("apps/apple-navigation/app.json"),
        source.join("app.json"),
    )
    .map_err(|error| error.to_string())?;
    let path = source.join("app.contract");
    fs::write(&path, include_str!("inset_work.contract")).map_err(|error| error.to_string())?;
    let mut device = Simulator::named(&format!("navigation-inset-work-{}", std::process::id()))?;
    let result = (|| -> Result<()> {
        let mut findings = Vec::new();
        for development in [true, false] {
            let product = build::build_app_from(
                Options {
                    simulator: true,
                    development,
                    reference: false,
                },
                "navigation-inset-work",
                &path,
            )?;
            device.install(&product)?;
            for (url, n) in [("/", 2), ("/many", 16)] {
                let cases = if development {
                    &[("", false), ("scroll-inset-extra-write", false), ("", true)][..]
                } else {
                    &[("", false)]
                };
                for &(seed, abort) in cases {
                    let mut arguments = vec![
                        "--url",
                        url,
                        "--scroll-inset-work",
                        "yes",
                        "--applier-seed",
                        seed,
                    ];
                    if abort {
                        arguments.extend(["--scroll-inset-abort", "yes"]);
                    }
                    let row = read_navigation(&mut device, &product, &arguments)?;
                    let context = format!(
                        "scrolls={n} development={development} seed={seed:?} abort={abort}"
                    );
                    if let Err(error) = check(&row, n, development, !seed.is_empty(), abort) {
                        findings.push(format!("{context}: {error}"));
                    }
                    let rows = row["geometry"].as_array().unwrap();
                    let writes = deltas(rows, "writes");
                    let origins = deltas(rows, "originWrites");
                    let times = rows
                        .iter()
                        .map(|r| r["milliseconds"].as_f64().unwrap())
                        .collect::<Vec<_>>();
                    eprintln!("{context}: writes={writes:?}; origin writes={origins:?}; cumulative ms={times:?}");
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

fn deltas(rows: &[Value], name: &str) -> Option<Vec<u64>> {
    let mut previous = 0;
    rows.iter()
        .map(|row| {
            let count = row[name].as_u64()?;
            let delta = count.checked_sub(previous)?;
            previous = count;
            Some(delta)
        })
        .collect()
}

fn check(row: &Value, n: u64, development: bool, seeded: bool, abort: bool) -> Result<()> {
    let rows = row["geometry"].as_array().ok_or("missing checkpoints")?;
    let expected = [n + 1, 0, n + 1, n, 1, 0, 1, 1, n + 1, 1, n + 3, 1, 1, 0];
    if row["failures"].as_array().is_none_or(|f| !f.is_empty()) || rows.len() != expected.len() {
        return Err(format!("incomplete work sequence: {row}").into());
    }
    let mut findings = Vec::new();
    let (refused, confirmed) = rows.split_last().unwrap();
    let before = confirmed.last().unwrap();
    if refused["refusal"].as_str().is_none_or(str::is_empty)
        || refused["scrolls"] != before["scrolls"]
        || refused["revision"] != before["revision"]
    {
        findings.push(format!(
            "refused URL changed scroll policy, identity or revision: {before} -> {refused}"
        ));
    }
    if development {
        let aborts = deltas(rows, "aborts").ok_or("missing or decreasing abort counter")?;
        if aborts[..12].iter().any(|&count| count != 0)
            || (abort && aborts[12] == 0)
            || (!abort && aborts[12] != 0)
            || aborts[13] != 0
        {
            findings.push(format!(
                "abort readings {aborts:?}, expected abort at final input = {abort}"
            ));
        }
        let writes = deltas(rows, "writes").ok_or("missing or decreasing write counter")?;
        let origins = deltas(rows, "originWrites").ok_or("missing or decreasing origin counter")?;
        let max_origins = [0, 0, 0, n, 1, 0, 0, 0, 0, 0, n + 3, 0, 1, 0];
        if origins[3] == 0
            || origins
                .iter()
                .zip(max_origins)
                .any(|(&actual, limit)| actual > limit)
        {
            findings.push(format!(
                "origin writes {origins:?} must exercise stage 3 and stay within {max_origins:?}"
            ));
        }
        if seeded {
            for (stage, (&actual, bound)) in writes.iter().zip(expected).enumerate() {
                if bound > 0 && actual > bound {
                    eprintln!("stage {stage} excess writes refused: {actual} > {bound}");
                } else if actual != 0 || bound != 0 {
                    findings.push(format!(
                        "stage {stage} seed: {actual} writes at bound {bound}"
                    ));
                }
            }
        } else if writes != expected {
            findings.push(format!("writes {writes:?}, expected {expected:?}"));
        }
    }
    let window_policies = [0, 0, 2, 2, 0, 0, 2, 2, 2, 2, 0, 2, 0];
    let route_policies = [0, 0, 2, 0, 0, 0, 0, 0, 2, 2, 0, 0, 0];
    let mut previous = Vec::new();
    for (stage, state) in confirmed.iter().enumerate() {
        let scrolls = state["scrolls"]
            .as_array()
            .ok_or("missing mounted scrolls")?;
        let mut route = Vec::new();
        let mut window = 0;
        for scroll in scrolls {
            let (policy, expected) = (
                scroll["policy"].as_u64(),
                match scroll["name"].as_str() {
                    Some("Route scroll") => {
                        route.push(scroll["node"].clone());
                        route_policies[stage]
                    }
                    Some("Window scroll") => {
                        window += 1;
                        window_policies[stage]
                    }
                    _ => return Err(format!("unnamed scroll: {scroll}").into()),
                },
            );
            if policy != Some(expected) {
                findings.push(format!(
                    "stage {stage}: {scroll}, expected policy {expected}"
                ));
            }
        }
        let count = n as usize + usize::from(stage >= 7) + usize::from(stage >= 9);
        if window != 1 || route.len() != count || !previous.iter().all(|id| route.contains(id)) {
            findings.push(format!("stage {stage}: want {count} retained route scrolls and one window scroll: {scrolls:?}"));
        }
        previous = route;
    }
    if findings.is_empty() {
        Ok(())
    } else {
        Err(findings.join("\n").into())
    }
}
