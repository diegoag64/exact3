//! The launch set a plan derives equals what `Open` asks (LLP 1162.000 D3). The real side
//! opens each app hostless through the door at a launch URL and takes the work it issued by
//! the end of `Open`; it reads nothing of the derivation. The derived side resolves the plan's
//! rows at the same URL. The two are compared as multisets: a derived request `Open` does not
//! make, or makes fewer times, is a wrong early request; a request `Open` makes that no row
//! derives is a miss, listed with the reason the set gives.
use exact_engine_api::Engine;
use exact_engine_interim::Interim;
use exact_loader::{launch::resolve, Request};
use exact_plan::launch_set::{Launch, LaunchRow, LaunchSet};
use exact_plan::{Plan, Value};
use std::path::{Path, PathBuf};

type Resolver = fn(&Plan, &LaunchRow, &str) -> Option<Request>;

/// One request, as both sides spell it: resource, source, origin grant, method, URL, headers,
/// body and whether forced.
type Asked = (
    String,
    String,
    String,
    String,
    String,
    Vec<(String, String)>,
    Vec<u8>,
    bool,
);

/// The door's work names neither its source nor its grant: they are read from the plan's row
/// of the resource it is for, as the runner reads them.
fn asked<C>(plan: &Plan, w: exact_engine_api::Work<C>) -> Asked {
    let r = plan.resources.iter().find(|r| plan.str(r.name) == w.target);
    let source = r.map_or("", |r| plan.str(r.source));
    let origin = plan.fetch_named(source).map_or("", |f| plan.str(f.origin));
    let (source, origin) = (source.to_string(), origin.to_string());
    (
        w.target, source, origin, w.method, w.url, w.headers, w.body, w.forced,
    )
}

/// The real side: what `Open` at `url` issued, from the door alone, or why it was refused.
fn opened(plan: &Plan, app: &Path, url: &str) -> Result<Vec<Asked>, String> {
    let mut engine = Interim::new(app, 1).expect("the app compiles hostless");
    engine.open(url).map_err(|refusal| refusal.detail)?;
    let work = engine.take_work().into_iter();
    Ok(work.map(|w| asked(plan, w)).collect())
}

/// The derived side: the plan's rows resolved at `url`, each with its row's source and grant.
fn derived(plan: &Plan, set: &LaunchSet, resolver: Resolver, url: &str) -> Vec<Asked> {
    let rows = set
        .rows
        .iter()
        .filter_map(|row| Some((row, resolver(plan, row, url)?)));
    let rows = rows.map(|(row, w)| (row.source.clone(), row.origin.clone(), asked(plan, w)));
    rows.map(|(source, origin, a)| (a.0, source, origin, a.3, a.4, a.5, a.6, a.7))
        .collect()
}

/// Launch URLs from the plan's routes: the root, each pattern with a sample, an empty and an
/// escaped parameter, and a path no route declares.
fn urls(plan: &Plan) -> Vec<String> {
    let mut urls = vec!["/".to_string(), "/no/such/place".into()];
    for route in plan.routes.iter().filter(|r| !r.notfound) {
        for sample in ["7", "", "a b&é~"] {
            let segments = plan
                .str(route.pattern)
                .split('/')
                .map(|s| match s.starts_with(':') {
                    true => exact_route::encode_uri_component(sample),
                    false => s.to_string(),
                });
            let url = segments.collect::<Vec<_>>().join("/");
            if !urls.contains(&url) {
                urls.push(url);
            }
        }
    }
    urls
}

#[derive(Default, Debug)]
struct Table {
    /// (app, URL, request) that a row derives and `Open` does not make.
    wrong: Vec<(String, String, Asked)>,
    /// (app, URL, request, why no row) that `Open` makes and no row derives.
    missed: Vec<(String, String, Asked, String)>,
    /// (app, URL, why) where `Open` was refused: the early set presumes a successful `Open`,
    /// so nothing is compared there.
    refused: Vec<(String, String, String)>,
    /// (URL, resource, method) of each derived request that is not a `GET`.
    not_get: Vec<(String, String, String)>,
    /// (app, URL, asked by `Open`, derived).
    lines: Vec<(String, String, usize, usize)>,
    apps: usize,
}

fn apps() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps");
    let mut apps: Vec<_> = std::fs::read_dir(&root)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    apps.retain(|app| app.join("app.contract").exists());
    apps.sort();
    apps
}

/// Every mismatch over `apps`, both directions, before any is fixed.
fn compare(apps: &[PathBuf], resolver: Resolver, mutate: fn(&mut LaunchSet)) -> Table {
    let mut table = Table::default();
    for app in apps {
        let name = app.file_name().unwrap().to_string_lossy().to_string();
        let source = app.join("app.contract");
        let Ok(plan) = contract::compile_path(&source) else {
            continue;
        };
        let root_declared = (plan.resources.iter())
            .any(|r| r.each.is_empty() && plan.fetch_named(plan.str(r.source)).is_some());
        if !root_declared || Interim::new(&source, 1).is_err() {
            continue;
        }
        table.apps += 1;
        let mut set = LaunchSet::derive(&plan);
        mutate(&mut set);
        for url in urls(&plan) {
            let ours = derived(&plan, &set, resolver, &url);
            let real = match opened(&plan, &source, &url) {
                Ok(real) => real,
                Err(why) => {
                    table.refused.push((name.clone(), url, why));
                    continue;
                }
            };
            table
                .lines
                .push((name.clone(), url.clone(), real.len(), ours.len()));
            for r in ours.iter().filter(|r| r.3 != "GET") {
                table.not_get.push((url.clone(), r.0.clone(), r.3.clone()));
            }
            let mut unmatched = real;
            for r in ours {
                match unmatched.iter().position(|u| *u == r) {
                    Some(i) => drop(unmatched.swap_remove(i)),
                    None => table.wrong.push((name.clone(), url.clone(), r)),
                }
            }
            for r in &unmatched {
                let why = set
                    .refused
                    .iter()
                    .find(|(n, _)| *n == r.0)
                    .map(|(_, why)| *why);
                let why = why.unwrap_or("derived, but not resolved here").to_string();
                table
                    .missed
                    .push((name.clone(), url.clone(), r.clone(), why));
            }
        }
    }
    table
}

/// The check: no wrong early request on any app, and the only misses are the ones the
/// admitted shape excludes by name, over at least six apps with a root declared source and
/// 18 launch URLs whose `Open` succeeds.
fn holds(table: &Table) -> Result<(), String> {
    if !table.not_get.is_empty() {
        return Err(format!("not a GET: {:#?}", table.not_get));
    }
    if !table.wrong.is_empty() {
        return Err(format!("wrong early requests: {:#?}", table.wrong));
    }
    let mut misses: Vec<_> = (table.missed.iter())
        .map(|(app, _, r, why)| (app.as_str(), r.0.as_str(), why.as_str()))
        .collect();
    misses.dedup();
    let expected = [(
        "navigation-forms",
        "item",
        "an argument the launch URL does not name",
    )];
    if misses != expected {
        return Err(format!("misses: {misses:#?}"));
    }
    let refused: Vec<_> = (table.refused.iter())
        .map(|(app, url, _)| (app.as_str(), url.as_str()))
        .collect();
    let unrouted = ["apple-images", "apple-list", "apple-tabs", "studio"];
    if refused != unrouted.map(|app| (app, "/no/such/place")) {
        return Err(format!("refused: {:#?}", table.refused));
    }
    match (table.apps, table.lines.len()) {
        (6.., 18..) => Ok(()),
        (apps, urls) => Err(format!("only {apps} apps and {urls} URLs compared")),
    }
}

fn print(table: &Table) {
    for (app, url, real, ours) in &table.lines {
        println!("{app:<18} {url:<22} open asks {real}  derived {ours}");
    }
    for (app, url, why) in &table.refused {
        println!("{app:<18} {url:<22} open refused: {why}");
    }
    for (app, url, r, why) in &table.missed {
        println!("miss {app} {url} {} {}: {why}", r.0, r.4);
    }
}

fn unchanged(_: &mut LaunchSet) {}

#[test]
fn launch_rows_equal_what_open_asks_on_every_app() {
    let table = compare(&apps(), resolve, unchanged);
    print(&table);
    holds(&table).unwrap();
}

fn notes() -> Vec<PathBuf> {
    vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/notes")]
}

fn probe() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/launch")
}

/// A seed fails for its own reason: a wrong early request of `resource` at `url`.
fn refuses(table: &Table, resource: &str, url: &str) {
    let why = holds(table).expect_err("the seed is refused");
    assert!(why.starts_with("wrong early requests"), "{why}");
    let wrong = |(_, u, r): &(String, String, Asked)| r.0 == resource && u == url;
    assert!(table.wrong.iter().any(wrong), "{:#?}", table.wrong);
}

/// The row a derivation that ignored `resource`'s gate and refusal would hold.
fn row_for(plan: &Plan, resource: &str, args: Vec<Launch>) -> LaunchRow {
    let r = plan.resources.iter().find(|r| plan.str(r.name) == resource);
    let f = plan.fetch_named(plan.str(r.unwrap().source)).unwrap();
    let names = plan.fetch_parts(f.params).map(|(n, _)| n.to_string());
    LaunchRow {
        resource: resource.into(),
        source: plan.str(plan.sources[f.source.0 as usize].name).into(),
        method: plan.str(f.method).into(),
        url: plan.str(f.url).into(),
        origin: plan.str(f.origin).into(),
        headers: vec![("Accept".into(), "application/json".into())],
        gate: Launch::Literal(Value::Bool(true)),
        args: names.zip(args).collect(),
    }
}

fn plan_of(app: &Path) -> Plan {
    contract::compile_path(&app.join("app.contract")).unwrap()
}

#[test]
fn launch_seed_detail_resolved_at_the_root_is_refused() {
    let seed = |set: &mut LaunchSet| {
        let detail = set
            .rows
            .iter_mut()
            .find(|r| r.resource == "detail")
            .unwrap();
        detail.gate = Launch::Literal(Value::Bool(true));
    };
    refuses(&compare(&notes(), resolve, seed), "detail", "/");
}

#[test]
fn launch_seed_another_id_is_refused() {
    let seed: Resolver = |plan, row, url| match url {
        "/notes/7" => resolve(plan, row, "/notes/2"),
        url => resolve(plan, row, url),
    };
    refuses(&compare(&notes(), seed, unchanged), "detail", "/notes/7");
}

/// The seed: `nonGet`'s row, which a derivation that read no method would hold. `Open` asks
/// it, as a `PATCH`, so the check refuses it for its method and not as a request `Open`
/// does not make.
#[test]
fn launch_seed_a_patch_row_is_refused() {
    let seed = |set: &mut LaunchSet| {
        let plan = plan_of(&probe());
        let row = row_for(&plan, "nonGet", vec![Launch::Literal(Value::str("1"))]);
        set.rows.push(row);
    };
    let table = compare(&[probe()], resolve, seed);
    let why = holds(&table).expect_err("the seed is refused");
    assert!(why.starts_with("not a GET"), "{why}");
    let patches = table
        .not_get
        .iter()
        .filter(|(_, r, m)| r == "nonGet" && m == "PATCH");
    assert_eq!(patches.count(), table.not_get.len());
    assert!(table.not_get.iter().any(|(url, _, _)| url == "/"));
}

#[test]
fn launch_seed_a_state_gated_row_is_refused() {
    let seed = |set: &mut LaunchSet| {
        set.rows = vec![row_for(&plan_of(&probe()), "stateGate", vec![])];
    };
    refuses(&compare(&[probe()], resolve, seed), "stateGate", "/");
}

/// Each shape outside the admitted one derives no row and says why, from the compiler's
/// own plan; the one it admits equals what `Open` asks.
#[test]
fn launch_refusals_are_named_and_the_admitted_row_is_asked() {
    let set = LaunchSet::<String>::derive(&plan_of(&probe()));
    // `deep` doubles its term at each of its 20 applications of `twice` (8,388,598 nodes
    // unbounded). It is refused once its row passes 256 nodes, and the step that passes
    // copies at most one term already counted, so it builds under 513; the rest, a few.
    assert!(set.visits[2] < 600, "{:?}", set.visits);
    let rows: Vec<_> = set.rows.iter().map(|r| r.resource.as_str()).collect();
    assert_eq!(rows, ["ok"]);
    let refused: Vec<_> = set
        .refused
        .iter()
        .map(|(n, why)| (n.as_str(), *why))
        .collect();
    assert_eq!(
        refused,
        [
            ("nonGet", "not a GET"),
            ("withBody", "not a GET"),
            ("secret", "names a secret"),
            ("stateGate", "reads state"),
            ("reply", "reads a reply"),
            ("clock", "reads the clock"),
            ("rows", "not a root resource"),
            ("platform", "not a declared source"),
            ("first", "another resource asks its source"),
            ("second", "another resource asks its source"),
            ("token", "reads a Forma token"),
            ("computed", "computed"),
            ("bad", "computed"),
            ("deep", "too large a term"),
        ]
    );
    let table = compare(&[probe()], resolve, unchanged);
    assert!(table.wrong.is_empty(), "{:#?}", table.wrong);
    // `Open` on the item route is refused, and nothing is compared there.
    let refused: Vec<_> = table
        .refused
        .iter()
        .map(|(_, u, w)| (u.as_str(), w))
        .collect();
    assert!(matches!(
        refused[..],
        [("/items/7", _), ("/items/a%20b%26%C3%A9~", _)]
    ));
    assert!(refused.iter().all(|(_, why)| why.contains("non-finite")));
    let asked = |r: &(String, String, Asked, String)| r.2 .0 == "ok";
    assert!(!table.missed.iter().any(asked));
    assert!(table
        .lines
        .iter()
        .all(|(_, _, real, ours)| *ours == 1 && *real > 1));
}

/// The compiler writes `seven() != parseId("7")` as a number against a string, which the
/// machine traps on, refusing `Open`; the reader derives no row for it.
#[test]
fn launch_an_equality_of_two_kinds_derives_no_row() {
    let source = probe().join("kinds/app.contract");
    let set = LaunchSet::<String>::derive(&contract::compile_path(&source).unwrap());
    let refused = [("kinds".to_string(), "compares values of different kinds")];
    assert_eq!((set.rows, set.refused), (vec![], refused.to_vec()));
    let plan = contract::compile_path(&source).unwrap();
    let why = opened(&plan, &source, "/").unwrap_err();
    assert!(
        why.contains("TypeMismatch") && why.contains("\"kinds\" gate"),
        "{why}"
    );
}

/// A plan whose one root `GET` is gated on `a op b`; `"param"` reads the top entry's path
/// parameter and `"route"` its name, both strings.
fn compared(a: &Value, b: &Value, op: exact_plan::Opcode) -> Plan {
    use exact_plan::{asm::Asm, builder::PlanBuilder, Stdlib, TypeKind};
    let mut builder = PlanBuilder::new(0, 1);
    let string = builder.primitive(TypeKind::String);
    let unit = builder.constant(&Value::Unit);
    let router = builder.record("Router", &[("tab", string)]);
    let nav = builder.slot("nav", router, unit);
    builder.set_router(nav);
    builder.route("item", "/items/:id", None, false, false);
    let seven = builder.str("7");
    let mut code = Asm::new();
    for v in [a, b] {
        match (v, v.as_str()) {
            (Value::Bool(b), _) => code.bool(*b),
            (Value::Number(n), _) => code.number(*n),
            (_, Some("param")) => code.load_slot(nav).call(Stdlib::Top).field(4).field(0),
            (_, Some("route")) => code.load_slot(nav).call(Stdlib::Top).field(1),
            _ => code.str(seven),
        };
    }
    code.simple(op);
    let gate = builder.code(code);
    let source = builder.source("s", &[], string);
    let origin = "https://x.example";
    builder.fetch(source, "GET", origin, origin, &[], &[], "", "", "");
    let r = builder.resource("r", "s", &[], string, None);
    builder.set_resource_gate(r, gate);
    builder.finish().unwrap()
}

/// A gate `a == b` or `a != b` over each pair of operands the reader admits derives no row,
/// by name, exactly when the machine traps comparing the two.
#[test]
fn launch_equality_admits_the_pairs_the_machine_compares() {
    let forms = [
        Value::Bool(true),
        Value::Number(7.0),
        Value::str("7"),
        Value::str("param"),
        Value::str("route"),
    ];
    for (a, b) in forms.iter().flat_map(|a| forms.iter().map(move |b| (a, b))) {
        for op in [exact_plan::Opcode::Eq, exact_plan::Opcode::Ne] {
            let set = LaunchSet::<String>::derive(&compared(a, b, op));
            let traps = exact_runner::compare::equal(a, b).is_none();
            let why: Vec<_> = set.refused.iter().map(|(_, why)| *why).collect();
            let refused = why == ["compares values of different kinds"];
            let row = !set.rows.is_empty();
            assert!(
                (refused, row) == (traps, row && !traps),
                "{a:?} {op:?} {b:?}: {why:?}"
            );
        }
    }
}

#[test]
fn launch_seed_a_duplicated_row_is_refused() {
    let seed = |set: &mut LaunchSet| {
        let list = set.rows.iter().find(|r| r.resource == "list").unwrap();
        set.rows.push(list.clone());
    };
    refuses(&compare(&notes(), resolve, seed), "list", "/");
}

#[test]
fn launch_seed_a_row_with_another_source_is_refused() {
    let seed = |set: &mut LaunchSet| {
        let detail = set.rows.iter_mut().find(|r| r.resource == "detail");
        detail.unwrap().source = "allNotes".into();
    };
    refuses(&compare(&notes(), resolve, seed), "detail", "/notes/7");
}
