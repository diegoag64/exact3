use super::*;
use serde_json::json;

fn seeded_ceiling_and_ratio_growth_are_refused() {
    assert!(calibration(1, 1000, 1000).is_ok());
    assert!(calibration(1, 1000, 1030).is_err());
    assert!(calibration(25001, 1_000_000, 1_000_000).is_err());
    assert!(calibration(51, 1000, 1000).is_err());
    assert!(ceiling(101, 100).is_err());
    assert!(ceiling(99, 100).is_ok());
    assert!(law(4., 2., Some(3.)).is_err());
    assert!(law(2., 2., Some(3.)).is_err());
    assert!(law(3., 2., Some(3.)).is_ok());
    assert!(law(3.3, 2., Some(3.)).is_err());
    assert!(law(3.149, 2., Some(3.)).is_ok());
    assert!(law(3.151, 2., Some(3.)).is_err());
    assert!(law(1.26, 1.25, None).is_err());
    assert!(noise_supported(0.04));
    assert!(!noise_supported(0.049));
    assert!(!noise_supported(f64::NAN));
    assert!(law(1., 2., None).is_ok());
    assert!(law(f64::NAN, 2., None).is_err());
    assert!(law(3., 2., Some(f64::NAN)).is_err());
}

fn notes() -> Vec<u8> {
    contract::compile_path(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes/app.contract"),
    )
    .unwrap()
    .encode()
}
fn samples(
    plan: &[u8],
    engine: &str,
    n: usize,
    turn: usize,
    rows: bool,
    repeats: usize,
) -> Vec<Sample> {
    if cfg!(debug_assertions) {
        panic!("cost requires cargo test --release");
    }
    let mut out = vec![];
    for i in 0..repeats + 2 {
        let refused = turn == if rows { 5 } else { 8 };
        let s = match (engine, rows, refused) {
            ("shell", _, true) => run_refused(shell(plan), n),
            ("interim", _, true) => run_refused(interim(plan), n),
            ("shell", false, false) => run(shell(plan), n, turn),
            ("interim", false, false) => run(interim(plan), n, turn),
            ("interim", true, false) => rows_run(interim(plan), n, turn),
            ("shell", true, false) => rows_run(shell(plan), n, turn),
            _ => panic!("unknown engine or subject"),
        };
        if (rows && turn == 2) || (!rows && turn == 3) {
            assert_eq!(s.revisions, 0, "unchanged replies publish nothing");
        }
        if !rows && !refused {
            let expected = if [2, 5, 7].contains(&turn) {
                "Note 1x"
            } else {
                "Note 1"
            };
            assert!(
                s.texts.iter().any(|t| t == expected),
                "turn {turn}: missing {expected}"
            );
            assert_eq!(
                s.changed,
                match turn {
                    1 => 2 * n + 2,
                    2 | 5 | 7 => 1,
                    3 => 0,
                    4 => 6,
                    6 => 5,
                    _ => unreachable!(),
                }
            );
        }
        if i >= 2 {
            out.push(s);
        }
    }
    out
}
fn low(v: impl Iterator<Item = u64>) -> f64 {
    v.min().unwrap() as f64
}
#[derive(Clone)]
struct Cell {
    n: usize,
    body: usize,
    phases: Vec<(String, f64)>,
    publications: Vec<usize>,
}
fn cell(v: &[Sample], n: usize) -> Cell {
    assert!(v.iter().all(|s| s.publications == v[0].publications));
    assert!(v.iter().all(|s| s
        .phases
        .iter()
        .map(|p| &p.0)
        .eq(v[0].phases.iter().map(|p| &p.0))));
    Cell {
        n,
        body: bodies(n, false).len(),
        publications: v[0].publications.clone(),
        phases: v[0]
            .phases
            .iter()
            .enumerate()
            .map(|(i, (name, _))| {
                (
                    name.clone(),
                    low(v.iter().map(|s| s.phases[i].1.instructions)),
                )
            })
            .collect(),
    }
}
fn assess(cells: &[Cell], control: bool, unchanged: bool, slope: f64) -> Vec<(String, f64, f64)> {
    let mut out = vec![];
    let (first, last) = (&cells[0], &cells[cells.len() - 1]);
    let total = |c: &Cell| c.phases.iter().map(|p| p.1).sum::<f64>();
    if control {
        for pair in cells.windows(2) {
            out.push((
                format!("control.{}-{}", pair[0].n, pair[1].n),
                total(&pair[1]) / total(&pair[0]),
                12.,
            ));
        }
    } else if unchanged {
        for c in cells {
            out.push((
                format!("unchanged-budget.{}", c.n),
                total(c) / (100_000. + 64. * c.body as f64),
                1.,
            ));
        }
    } else {
        for (i, (name, _)) in first.phases.iter().enumerate() {
            if name == "layout+scene" {
                continue;
            }
            let reply = ["list-reply", "refresh-reply"].contains(&name.as_str());
            let end = (i + 1..first.phases.len())
                .find(|j| first.phases[*j].0 != "layout+scene")
                .unwrap_or(first.phases.len());
            let stage = |c: &Cell| c.phases[i..end].iter().map(|p| p.1).sum::<f64>();
            let x = stage(first) - if reply { slope * first.body as f64 } else { 0. };
            let y = stage(last) - if reply { slope * last.body as f64 } else { 0. };
            assert!(
                x > 0. && y > 0.,
                "decoder allowance exceeds action cost; refit conservatively"
            );
            out.push((
                format!("{name}{}.10-10000", if reply { "-residual" } else { "" }),
                y / x,
                1.25,
            ));
        }
    }
    let mut p = 0;
    for (i, (name, a)) in first.phases.iter().enumerate() {
        if name != "layout+scene" {
            continue;
        }
        let k = first.publications[p];
        let big = last.publications[p];
        assert!(cells
            .iter()
            .all(|c| c.publications.len() == first.publications.len()));
        let ratio = last.phases[i].1 / a
            * if k == 0 {
                assert_eq!(big, 0);
                1.
            } else {
                assert!(big > 0);
                k as f64 / big as f64
            };
        out.push((
            format!(
                "publication-{p}-{}.10-10000",
                if k == 0 { "empty" } else { "per-node" }
            ),
            ratio,
            1.25,
        ));
        p += 1;
    }
    out
}
fn table(name: &str) -> toml::Table {
    toml::from_str(
        &std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(name))
            .unwrap(),
    )
    .unwrap()
}
fn finish(errors: Vec<String>) {
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}
fn blocking() -> Vec<String> {
    let plan = notes();
    let generated = rows_plan();
    assert!(
        table("awaited.toml")["subjects"]
            .as_table()
            .unwrap()
            .is_empty(),
        "both subjects construct; remove stale subject entries"
    );
    let limits = table("ratchets.toml");
    let mut errors = vec![];
    for (family, p, turns, engines) in [
        ("notes", &plan, 8, &["shell", "interim"][..]),
        ("rows", &generated, 5, &["shell", "interim"][..]),
    ] {
        let refused = refused_plan(family);
        for engine in engines {
            for n in [10, 100] {
                for turn in 1..=turns {
                    let v = samples(
                        if turn == turns { &refused } else { p },
                        engine,
                        n,
                        turn,
                        family == "rows",
                        5,
                    );
                    let count = median(v.iter().map(|s| s.cost().instructions).collect());
                    let key = format!("{family}.{engine}.{n}.{turn}");
                    println!(
                        "{}",
                        json!({"ceiling":key, "measured":count, "summary":summary(&v)})
                    );
                    let limit = limits["ceilings"]
                        .get(&key)
                        .and_then(toml::Value::as_integer)
                        .filter(|n| *n > 0);
                    match limit {
                        Some(limit) => {
                            if let Err(e) = ceiling(count, limit as u64) {
                                errors.push(format!("{key}: {e}"));
                            }
                        }
                        None => errors.push(format!("{key}: record today's measurement plus 5%")),
                    }
                }
            }
        }
    }
    errors
}
fn instrument() -> Vec<String> {
    let plan = notes();
    let empty = median(
        (0..100)
            .map(|_| measured(|| std::hint::black_box(())).1.instructions)
            .collect(),
    );
    let mut errors = vec![];
    if empty > 25_000 {
        errors.push(format!(
            "empty bracket {empty} exceeds 25000; qualify the counter"
        ));
    }
    for engine in ["shell", "interim"] {
        let a = samples(&plan, engine, 100, 5, false, 15);
        let b = samples(&plan, engine, 100, 5, false, 15);
        let x = median(a.iter().map(|s| s.cost().instructions).collect());
        let y = median(b.iter().map(|s| s.cost().instructions).collect());
        let difference = x.abs_diff(y) as f64 / x.min(y) as f64;
        println!("instrument {engine}: {x}, {y}; difference {difference}; empty {empty}");
        if let Err(e) = calibration(empty, x, y) {
            errors.push(format!("{engine}: {e}"));
        }
    }
    errors
}
#[test]
#[ignore = "hourly: complete scaling at 10, 100, 1000 and 10000"]
fn hourly() {
    replay(true);
}
#[test]
#[ignore = "measurement: one complete run without accepting awaited entries"]
fn variation() {
    replay(false);
}
fn replay(acceptance: bool) {
    let awaited = table("awaited.toml");
    let mut errors = vec![];
    let (plan, generated) = (notes(), rows_plan());
    let mut seen = std::collections::BTreeSet::new();
    for (family, base, turns, engines) in [
        ("notes", &plan, 8, &["shell", "interim"][..]),
        ("rows", &generated, 5, &["shell", "interim"][..]),
    ] {
        let refused = refused_plan(family);
        for engine in engines {
            for turn in 1..=turns {
                let mut cells = vec![];
                for n in [10, 100, 1000, 10000] {
                    let v = samples(
                        if turn == turns { &refused } else { base },
                        engine,
                        n,
                        turn,
                        family == "rows",
                        7,
                    );
                    let mut c = cell(&v, n);
                    c.body += usize::from(
                        (family == "notes" && [2, 7].contains(&turn))
                            || (family == "rows" && turn == 3),
                    );
                    println!(
                        "{}",
                        json!({"family":family,"engine":engine,"n":n,"turn":turn,"body":c.body,"minimum_phases":c.phases,"summary":summary(&v)})
                    );
                    cells.push(c);
                }
                let slope = awaited["decode"][family].as_float().unwrap();
                let control = (family == "notes" && turn == 1) || (family == "rows" && turn == 4);
                let unchanged = (family == "notes" && turn == 3) || (family == "rows" && turn == 2);
                for (metric, ratio, bound) in assess(&cells, control, unchanged, slope) {
                    let key = format!("{family}.{engine}.{turn}.{metric}");
                    seen.insert(key.clone());
                    let recorded = awaited["laws"].get(&key).and_then(toml::Value::as_float);
                    println!("LAW {}", json!({"key":key,"ratio":ratio,"bound":bound}));
                    if acceptance {
                        if let Err(e) = law(ratio, bound, recorded) {
                            errors.push(format!("{key}: {e}"));
                        }
                    }
                }
            }
        }
    }
    for key in awaited["laws"].as_table().unwrap().keys() {
        if !seen.contains(key) {
            errors.push(format!(
                "{key}: stale awaited law; remove or restore coverage"
            ));
        }
    }
    finish(errors);
}

struct Seed {
    n: usize,
    power: u32,
    mode: &'static str,
    mounted: Vec<u64>,
}
impl Seed {
    fn work(&self) {
        let mut value = 1u64;
        if ["mounted-walk", "publish-one-walk"].contains(&self.mode) {
            for view in &self.mounted {
                value = std::hint::black_box(value.wrapping_add(*view));
            }
            std::hint::black_box(value);
            return;
        }
        let count = match self.mode {
            "small-linear" => 100_000 + self.n * 10,
            "refused-linear" | "unchanged-linear" => self.n * 64,
            _ => self.n.pow(self.power) * 64,
        };
        for i in 0..count {
            value = std::hint::black_box(value.wrapping_add(i as u64));
        }
        std::hint::black_box(value);
    }
}
impl Engine for Seed {
    type Capability = ();
    fn info(_: &()) -> CapabilityInfo {
        panic!("seed issues no work")
    }
    fn post(&mut self, _: Event) -> Verdict {
        Verdict::Queued
    }
    fn run(&mut self) -> Verdict {
        if self.mode != "publish-one-walk" {
            self.work();
        }
        if self.mode == "refused-linear" {
            Verdict::CommitRefused
        } else {
            Verdict::Accepted
        }
    }
    fn deliver(&mut self, _: &(), _: Reply) -> Verdict {
        if self.mode == "old" || self.mode == "unchanged-linear" {
            self.run()
        } else {
            Verdict::Accepted
        }
    }
    fn take_revision(&mut self) -> Result<Option<Revision>, String> {
        if self.mode == "old" || self.mode == "publish-one-walk" {
            self.work();
        }
        Ok(
            if !["old", "refused-linear", "unchanged-linear"].contains(&self.mode) {
                Some({
                    let mut r = Revision::default();
                    r.nodes.push(Default::default());
                    r
                })
            } else {
                None
            },
        )
    }
    fn sync(&mut self, _: Question) -> Result<Answered, Verdict> {
        panic!("seed needs no lookup")
    }
    fn take_work(&mut self) -> Vec<Work<()>> {
        vec![]
    }
    fn take_cancelled(&mut self) -> Vec<Ticket> {
        vec![]
    }
    fn resize(&mut self, _: Viewport) -> Verdict {
        panic!("seed needs no layout")
    }
    fn acknowledge(&mut self, _: Acknowledgement) -> Verdict {
        panic!("seed publishes nothing")
    }
    fn refuse(&mut self, _: Acknowledgement) -> Verdict {
        panic!("seed publishes nothing")
    }
    fn open(&mut self, _: &str) -> Result<String, Refusal> {
        Ok("/".into())
    }
    fn url(&self) -> String {
        "/".into()
    }
    fn turns(&self, _: u64) -> Vec<Turn> {
        vec![]
    }
}
fn seed_ratio(power: u32, reply: bool, publication: bool) -> f64 {
    let mut costs = vec![];
    for n in [100, 1000] {
        let mut e = Seed {
            n,
            power,
            mode: "old",
            mounted: vec![],
        };
        costs.push(median(
            (0..9)
                .map(|_| {
                    measured(|| {
                        if publication {
                            e.take_revision().unwrap();
                        } else if reply {
                            e.deliver(&(), response(b"unchanged"));
                        } else {
                            e.run();
                        }
                    })
                    .1
                    .instructions
                })
                .collect(),
        ) as f64);
    }
    costs[1] / costs[0]
}
fn seeded_engines_are_judged_through_the_interface() {
    for (power, reply, publication, passes) in [
        (2, false, false, false),
        (1, true, false, false),
        (0, false, false, true),
        (1, false, true, false),
        (0, false, true, true),
    ] {
        let ratio = seed_ratio(power, reply, publication);
        let verdict = law(ratio, 1.25, None);
        println!(
            "seed power={power} reply={reply} publication={publication}: {ratio}, {verdict:?}"
        );
        assert_eq!(verdict.is_ok(), passes);
    }
}
#[test]
#[ignore = "negative command: the acceptance law must refuse this engine"]
fn seeded_quadratic_acceptance_fails() {
    law(seed_ratio(2, false, false), 1.25, None).unwrap();
}

#[test]
fn seeded_blocking_acceptance() {
    seeded_ceiling_and_ratio_growth_are_refused();
    seeded_flat_laws();
    seeded_engines_are_judged_through_the_interface();
    let mut errors = recorded_limits_only_fall();
    errors.extend(measured_noise());
    errors.extend(instrument());
    errors.extend(blocking());
    finish(errors);
}

fn recorded_limits_only_fall() -> Vec<String> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut errors = vec![];
    for (file, section) in [
        ("ratchets.toml", "ceilings"),
        ("awaited.toml", "laws"),
        ("awaited.toml", "decode"),
    ] {
        let path = format!("engine/cost/{file}");
        let listing = std::process::Command::new("git")
            .current_dir(&root)
            .args(["ls-tree", "main", "--", &path])
            .output()
            .unwrap();
        assert!(
            listing.status.success(),
            "read main before checking ratchets"
        );
        if listing.stdout.is_empty() {
            continue;
        }
        let old = std::process::Command::new("git")
            .current_dir(&root)
            .args(["show", &format!("main:{path}")])
            .output()
            .unwrap();
        assert!(old.status.success(), "read the ratchet recorded on main");
        let previous: toml::Table =
            toml::from_str(std::str::from_utf8(&old.stdout).unwrap()).unwrap();
        let current = table(file);
        for (key, value) in current[section].as_table().unwrap() {
            if let Some(prior) = previous[section].get(key) {
                let number = |v: &toml::Value| {
                    v.as_float()
                        .unwrap_or_else(|| v.as_integer().unwrap() as f64)
                };
                if number(value) > number(prior) {
                    errors.push(format!("{path} {key}: recorded limits may only fall"));
                }
            }
        }
    }
    errors
}

fn refused_plan(family: &str) -> Vec<u8> {
    let base = if family == "notes" {
        include_str!("../../../apps/notes/app.contract")
    } else {
        include_str!("rows.contract")
    };
    let base = base.replace("color=\"note.ink\"", "color=\"black\"");
    let base = base.replacen("  view\n", "  state divisor = 1\n  derive checked = 1 / divisor\n  action refuse\n    divisor = 0\n  view\n", 1);
    let marker = if family == "notes" {
        "      for e in stack"
    } else {
        "      for item in list"
    };
    contract::compile(&base.replacen(
        marker,
        &format!(
            "      button press=refuse testId=\"refuse\"\n        text `${{checked}}`\n{marker}"
        ),
        1,
    ))
    .unwrap()
    .encode()
}
fn seeded_flat_laws() {
    for (name, k, expected) in [
        ("small-linear", 1, vec!["press.10-10000"]),
        ("mounted-walk", 1, vec!["press.10-10000"]),
        ("refused-linear", 0, vec!["refused.10-10000"]),
        (
            "publish-one-walk",
            1,
            vec!["publication-0-per-node.10-10000"],
        ),
        (
            "unchanged-linear",
            0,
            vec!["unchanged-budget.1000", "unchanged-budget.10000"],
        ),
    ] {
        let mut cells = vec![];
        let mut accepted_costs = vec![];
        for n in [10, 100, 1000, 10000] {
            let mut e = Seed {
                n,
                power: 0,
                mode: name,
                mounted: (0..n as u64).collect(),
            };
            let a = low((0..3).map(|_| {
                let reply = response(b"unchanged");
                measured(|| {
                    let v = if name == "unchanged-linear" {
                        e.deliver(&(), reply)
                    } else {
                        e.run()
                    };
                    assert_eq!(
                        v,
                        if name == "refused-linear" {
                            Verdict::CommitRefused
                        } else {
                            Verdict::Accepted
                        }
                    );
                })
                .1
                .instructions
            }));
            let p = low((0..3).map(|_| {
                measured(|| {
                    let r = e.take_revision().unwrap();
                    assert_eq!(r.as_ref().map_or(0, |r| r.nodes.len()), k);
                })
                .1
                .instructions
            }));
            if name != "unchanged-linear" {
                accepted_costs.push(low((0..3).map(|_| {
                    measured(|| {
                        assert_eq!(e.deliver(&(), response(b"accepted")), Verdict::Accepted)
                    })
                    .1
                    .instructions
                })));
            }
            let label = if name == "refused-linear" {
                "refused"
            } else if name == "unchanged-linear" {
                "list-reply"
            } else {
                "press"
            };
            let mut c = Cell {
                n,
                body: b"unchanged".len(),
                phases: vec![(label.into(), a), ("layout+scene".into(), p)],
                publications: vec![k],
            };
            if name == "publish-one-walk" {
                c.phases.remove(0);
            }
            cells.push(c);
        }
        if !accepted_costs.is_empty() {
            assert!(law(accepted_costs[3] / accepted_costs[0], 1.25, None).is_ok());
        }
        if name == "small-linear" {
            let total = |i: usize| cells[i].phases.iter().map(|p| p.1).sum::<f64>();
            let old = total(2) / total(1);
            assert!(law(old, 2., None).is_ok());
            println!("small-linear 100-to-1000: {old}; old law passes");
        }
        let checks = assess(&cells, false, name == "unchanged-linear", 0.);
        let failures: Vec<_> = checks
            .iter()
            .filter(|(_, r, b)| law(*r, *b, None).is_err())
            .map(|(k, _, _)| k.as_str())
            .collect();
        println!("seed {name}: {checks:?}; refused {failures:?}");
        assert_eq!(failures, expected, "{name}");
    }
}

#[test]
#[ignore = "measurement: shared source decoder per-byte fit"]
fn decoder_fit() {
    for (family, bytes, source) in [
        ("notes", notes(), "allNotes"),
        ("rows", rows_plan(), "rows"),
    ] {
        let plan = exact_plan::Plan::decode(&bytes).unwrap();
        let ty = plan
            .resources
            .iter()
            .find(|r| plan.str(r.name) == "list")
            .unwrap()
            .ty;
        let mut points = vec![];
        for n in [10, 100, 1000, 10000] {
            let body = bodies(n, true);
            let cost = low((0..5).map(|_| {
                let reply = exact_runner::Outcome::Response(exact_runner::Response {
                    status: 200,
                    headers: vec![],
                    body: body.clone(),
                });
                let (value, cost) = measured(|| {
                    exact_runner::runner::decode_source_reply(&plan, ty, source, reply).unwrap()
                });
                std::hint::black_box(value);
                cost.instructions
            }));
            points.push((body.len() as f64, cost));
        }
        let x = points.iter().map(|p| p.0).sum::<f64>() / 4.;
        let y = points.iter().map(|p| p.1).sum::<f64>() / 4.;
        let slope = points.iter().map(|p| (p.0 - x) * (p.1 - y)).sum::<f64>()
            / points.iter().map(|p| (p.0 - x).powi(2)).sum::<f64>();
        let intercept = y - slope * x;
        let residual = points
            .iter()
            .map(|p| (p.1 - intercept - slope * p.0).abs())
            .fold(0., f64::max);
        println!(
            "FIT {}",
            json!({"family":family,"points":points,"slope":slope,"intercept":intercept,"max_residual":residual})
        );
    }
}

fn measured_noise() -> Vec<String> {
    use std::collections::BTreeMap;
    let text = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("variation.jsonl"),
    )
    .unwrap();
    let records: Vec<Value> = text
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    for r in records.iter().filter(|r| r["kind"] == "rejected") {
        let v: Vec<f64> = serde_json::from_value(r["ratios"].clone()).unwrap();
        let spread = v.iter().copied().fold(0., f64::max)
            / v.iter().copied().fold(f64::INFINITY, f64::min)
            - 1.;
        assert!(
            !noise_supported(spread),
            "the noisy k=3 study is refused by the same qualification"
        );
    }
    let mut groups = BTreeMap::<(u64, String, String, usize), Vec<Cell>>::new();
    for r in records.iter().filter(|r| r["kind"] == "cell") {
        let key = (
            r["run"].as_u64().unwrap(),
            r["family"].as_str().unwrap().into(),
            r["engine"].as_str().unwrap().into(),
            r["turn"].as_u64().unwrap() as usize,
        );
        groups.entry(key).or_default().push(Cell {
            n: r["n"].as_u64().unwrap() as usize,
            body: r["body"].as_u64().unwrap() as usize,
            phases: serde_json::from_value(r["minimum_phases"].clone()).unwrap(),
            publications: serde_json::from_value(r["publications"].clone()).unwrap(),
        });
    }
    assert_eq!(groups.len(), 130, "retain five complete 104-cell runs");
    let mut ratios = BTreeMap::<String, Vec<f64>>::new();
    for ((run, family, engine, turn), mut cells) in groups {
        cells.sort_by_key(|c| c.n);
        assert_eq!(
            cells.iter().map(|c| c.n).collect::<Vec<_>>(),
            [10, 100, 1000, 10000]
        );
        let control = (family == "notes" && turn == 1) || (family == "rows" && turn == 4);
        let unchanged = (family == "notes" && turn == 3) || (family == "rows" && turn == 2);
        for (metric, ratio, _) in assess(
            &cells,
            control,
            unchanged,
            if family == "notes" { 122. } else { 123. },
        ) {
            let key = format!("{family}.{engine}.{turn}.{metric}");
            let recorded = records
                .iter()
                .find(|r| r["kind"] == "law" && r["run"] == run && r["key"] == key)
                .unwrap()["ratio"]
                .as_f64()
                .unwrap();
            assert!(
                (recorded - ratio).abs() <= ratio * 1e-12,
                "variation ratios use the replay evaluator"
            );
            ratios.entry(key).or_default().push(ratio);
        }
    }
    assert_eq!(ratios.len(), 84);
    let mut errors = vec![];
    for engine in ["shell", "interim"] {
        let (key, spread) = ratios
            .iter()
            .filter(|(k, _)| k.split('.').nth(1) == Some(engine))
            .map(|(k, v)| {
                assert_eq!(v.len(), 5);
                (
                    k,
                    v.iter().copied().fold(0., f64::max)
                        / v.iter().copied().fold(f64::INFINITY, f64::min)
                        - 1.,
                )
            })
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap();
        println!("ratio variation {engine}: {spread} at {key}; allowance {RATIO_NOISE}");
        if !noise_supported(spread) {
            errors.push(format!("{engine}: increase readings; the measured noise must fit and still refuse a 10% rise"));
        }
    }
    errors
}

fn noise_supported(spread: f64) -> bool {
    spread.is_finite()
        && (0. ..=RATIO_NOISE).contains(&spread)
        && RATIO_NOISE <= 0.05
        && law(3. * 1.1 / (1. + spread), 2., Some(3.)).is_err()
}
