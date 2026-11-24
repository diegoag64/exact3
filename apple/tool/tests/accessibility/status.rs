#[path = "../navigation_forms/observer.rs"]
mod observer;

use exact_apple_tool::{
    build::{self, Options, Product},
    root,
    simulator::{self, simctl},
    Result,
};
use std::path::Path;

const AUTHORED_INERT: &str = include_str!("authored-inert.contract");

fn inert_descendants(scene: &exact_scene::Snapshot) -> Result<(u32, u32)> {
    use exact_scene::Role;

    let order = scene.all_reading_order();
    let status = order
        .iter()
        .copied()
        .find(|&id| scene.role(id) == Some(Role::Status))
        .ok_or("missing status")?;
    let control = order
        .into_iter()
        .find(|&id| {
            scene.content_name(id).as_deref() == Some("Count item")
                && scene.role(id) == Some(Role::Button)
        })
        .ok_or("missing child button")?;
    Ok((status, control))
}

#[test]
fn authored_inert_in_the_scene() -> Result<()> {
    use exact_engine_api::{
        Acknowledgement, Answered, Engine, Event, Metrics, Platform, Question, Verdict, Viewport,
    };
    use exact_engine_interim::{Interim, Links};
    use exact_scene::{Entry, Snapshot, Table, Text};

    struct Measure;
    impl Platform for Measure {
        fn measure(&self, text: &str, size: f32, width: f32) -> Metrics {
            let advance = (text.len() as f32 * size).min(width);
            Metrics {
                width: advance,
                height: size,
                baseline: size,
            }
        }
    }

    let plan = contract::compile(AUTHORED_INERT).map_err(|error| error.to_string())?;
    assert!(plan.bindings.iter().any(|binding| {
        binding.kind == exact_plan::BindingKind::Prop
            && binding.id == exact_kernel::PropId::Inert as u16
    }));
    let mut engine = Interim::from_plan(
        &plan.encode(),
        1,
        Box::new(Measure),
        Viewport {
            width: 390.,
            height: 844.,
            font: 17.,
        },
        Links::ALL,
    )?;
    engine.open("/").map_err(|error| error.detail)?;
    let mut scene = Snapshot::default();
    let revision = engine
        .take_revision()?
        .ok_or("missing authored inert publication")?;
    scene.apply(&revision)?;
    let (status, control) = inert_descendants(&scene)?;
    assert_eq!(
        scene.row::<Text>(status).map(|(_, s)| s.as_str()),
        Some("Inventory ready")
    );
    let intermediate = scene
        .parent(status)
        .ok_or("missing intermediate container")?;
    let ancestor = scene
        .parent(intermediate)
        .ok_or("missing inert container")?;
    let find = |engine: &mut Interim, test_id: &str| match engine.sync(Question::Find {
        test_id: test_id.into(),
    }) {
        Ok(Answered::Node(Some(node))) => node,
        other => panic!("missing {test_id}: {other:?}"),
    };
    assert_eq!(scene.parent(control), Some(intermediate));
    let mut covered_revision = revision.clone();
    covered_revision.header.tables |= 1 << Table::Entry as u32;
    covered_revision.entries = vec![
        Entry::new(1, ancestor, 0, 0, 0, 0),
        Entry::new(2, 0, 0, 1, 0, 0),
    ];
    let mut covered_scene = Snapshot::default();
    covered_scene.apply(&covered_revision)?;
    let covered_order = covered_scene.reading_order();
    assert!(!covered_order.contains(&status) && !covered_order.contains(&control));
    assert_eq!(inert_descendants(&covered_scene)?, (status, control));
    eprintln!(
        "covered scene seed: both descendants are structural and absent from live reading order"
    );
    let live_order = scene.reading_order();
    let initial = [
        scene.inert(ancestor),
        scene.inert(status),
        scene.inert(control),
        !scene.takes_input(control),
        !live_order.contains(&status),
        !live_order.contains(&control),
    ];
    eprintln!(
        "authored inert scene: gates={initial:?} tables={:#x}",
        revision.header.tables,
    );
    #[cfg(exact_native)]
    eprintln!(
        "inert ancestor Covered={:?} Effect={:?}",
        scene.row::<exact_scene::Covered>(ancestor),
        scene.row::<exact_scene::Effect>(ancestor)
    );
    let h = revision.header;
    let acknowledgement = Acknowledgement::new(h.session, h.revision, h.generation);
    assert_eq!(engine.acknowledge(acknowledgement), Verdict::Accepted);
    let reveal = find(&mut engine, "uncover");
    assert_eq!(engine.post(Event::Press { node: reveal }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    let revision = engine
        .take_revision()?
        .ok_or("missing uncovered publication")?;
    scene.apply(&revision)?;
    assert!(!scene.inert(status) && scene.takes_input(control));
    let uncovered_order = scene.reading_order();
    assert!(uncovered_order.contains(&status) && uncovered_order.contains(&control));
    assert!(
        initial == [false; 6] || initial == [true; 6],
        "partial inert scene gates: {initial:?}"
    );
    check_authored_inert(initial == [true; 6], "scene gates and live reading order")
}

fn check_authored_inert(held: bool, reading: &str) -> Result<()> {
    let awaited: toml::Value =
        toml::from_str(include_str!("../../../awaited.toml")).map_err(|error| error.to_string())?;
    let waiting = awaited
        .get("accessibility")
        .and_then(|table| table.get("authored_inert"))
        .is_some();
    match (held, waiting) {
        (true, false) => Ok(()),
        (false, true) => {
            eprintln!("authored inert awaited: {reading}");
            Ok(())
        }
        (true, true) => {
            Err(format!("{reading} now holds; remove the authored inert awaited entry").into())
        }
        (false, false) => Err(format!("authored inert failed: {reading}").into()),
    }
}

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
        ("inert-development", 0, true),
        ("inert-release", 0, false),
        ("inert-uncover-seed", 0, true),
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
            let source = if name == "inert-uncover-seed" {
                let anchor = "    covered = false\n";
                let occurrences = AUTHORED_INERT.matches(anchor).count();
                if occurrences != 1 {
                    return Err(
                        format!("inert uncover seed anchor matched {occurrences} times").into(),
                    );
                }
                AUTHORED_INERT.replacen(anchor, "    covered = true\n", 1)
            } else if retained == 0 {
                AUTHORED_INERT.to_owned()
            } else {
                format!(
                    "{}      for row in range({retained}) key=row\n        box width=0 height=0\n",
                    include_str!("status.contract")
                )
            };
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
                .into());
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
                        .into());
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
    inert_receipts(log, &native)?;
    let prefix = "STATUS INERT uncover seed refused:";
    if log
        .lines()
        .filter(|line| line.trim_start().starts_with(prefix))
        .count()
        != 1
    {
        return Err("the no-op Uncover escaped the outside transition check".into());
    }
    Ok(())
}

fn inert_receipts(log: &str, native: &str) -> Result<()> {
    let readings = ["inert-development", "inert-release"].map(|name| -> Result<bool> {
        let prefix = format!("STATUS INERT {name} ");
        let result = log
            .lines()
            .find_map(|line| line.trim_start().strip_prefix(&prefix))
            .ok_or_else(|| format!("missing outside status and hit result for {name}"))?;
        let fields: Vec<_> = result.split_whitespace().collect();
        let [token, cold, live, activated] = fields.as_slice() else {
            return Err(format!("invalid outside inert result: {result}").into());
        };
        let marker = format!("Exact status {token} ");
        let mut phase = "";
        let mut phases = Vec::new();
        let mut posts = Vec::new();
        for row in native
            .lines()
            .filter_map(|line| line.split_once(&marker).map(|(_, tail)| tail))
        {
            if let Some(next) = row.strip_prefix("phase ") {
                phase = next;
                phases.push(phase);
            }
            if let Some(post) = row.strip_prefix("post ") {
                posts.push((phase, post));
            }
        }
        assert_eq!(phases, ["initial", "uncover", "cover", "uncover-again"]);
        let (expected, premature): (&[(&str, &str)], &[(&str, &str)]) =
            if name == "inert-development" {
                (
                    &[("uncover", "Inventory ready"), ("uncover-again", "Inventory ready")],
                    &[("initial", "Inventory ready")],
                )
            } else {
                (&[], &[])
            };
        eprintln!(
            "authored inert {name}: exposed cold={cold} live={live}, activated={activated}, posts={posts:?}"
        );
        let held = [*cold, *live, *activated] == ["000", "000", "false"] && posts == expected;
        let missing = [*cold, *live, *activated] == ["111", "111", "true"] && posts == premature;
        if !held && !missing {
            return Err(format!("{name}: changed inert behavior {result}; posts: {posts:?}").into());
        }
        Ok(held)
    });
    let [development, release] = readings;
    let (development, release) = (development?, release?);
    assert_eq!(
        development, release,
        "both builds expose the same inert behavior"
    );
    check_authored_inert(
        development,
        "outside tree, coordinate tap and announcement receipts",
    )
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
        return Err(format!(
            "candidate work for the unrelated and text-only edits was {ordinary:?}, expected two visits each"
        ));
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
