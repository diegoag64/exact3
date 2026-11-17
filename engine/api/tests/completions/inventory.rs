use exact_engine_api::*;
use exact_engine_interim::Interim;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Inventory {
    pub family: BTreeMap<String, usize>,
    pub row: Vec<Row>,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub id: String,
    pub family: String,
    pub kind: String,
    pub protocol: Vec<String>,
    pub compares: Compares,
    pub in_turn: String,
    pub status: String,
    pub interim: String,
    pub shell: String,
    pub evidence: String,
    pub scope: String,
    pub finding: Vec<String>,
    #[serde(default)]
    pub explorer: Vec<String>,
}
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Compares {
    pub session: bool,
    pub generation: bool,
    pub owner: bool,
}
pub fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}
pub fn load() -> Inventory {
    let text = std::fs::read_to_string(root().join("engine/api/tables/completions.toml"))
        .expect("declare every completion family in engine/api/tables/completions.toml");
    toml::from_str(&text).expect("completion table follows its closed schema")
}

// The names come from paths that rustc resolves, rather than a second string list.
// Method pointers also check the receiver's trait implementation.
fn protocols() -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    macro_rules! entry {
        ($($path:ident)::+, { $($fields:tt)* }) => {{
            let _ = $($path)::+ { $($fields)* };
            names.insert(stringify!($($path)::+).replace(' ', ""));
        }};
        ($($path:ident)::+, ($value:expr)) => {{
            let _ = $($path)::+($value);
            names.insert(stringify!($($path)::+).replace(' ', ""));
        }};
        ($($path:ident)::+) => {{
            let _ = $($path)::+;
            names.insert(stringify!($($path)::+).replace(' ', ""));
        }};
    }
    macro_rules! method {
        ($interface:path, $method:ident, $implementation:ty) => {{
            let _ = <$implementation as $interface>::$method;
            names.insert(concat!(stringify!($interface), "::", stringify!($method)).into());
        }};
    }
    method!(exact_engine_api::Engine, deliver, Interim);
    entry!(exact_engine_api::Reply::Response, { status: 200, headers: vec![], body: vec![] });
    entry!(exact_engine_api::Reply::Failed, { kind: FailureKind::Network, message: String::new() });
    entry!(exact_engine_api::Reply::Called, (Ok(vec![])));
    method!(
        exact_engine_api::Calls,
        take_calls,
        exact_engine_interim::Calling<exact_engine_calls::AppSources>
    );
    entry!(exact_engine_api::Event::Clock, { by_ms: Some(0.) });
    method!(exact_engine_api::Deadlines, deadline, Interim);
    method!(exact_engine_api::Deadlines, live_clock, Interim);
    entry!(exact_engine_api::Event::Observed, { record: Observation::default(), value: vec![] });
    entry!(exact_engine_api::Event::Shown, { revision: 1, generation: 1, input: Box::new(Event::Back) });
    entry!(exact_engine_api::Event::Press, { node: 1 });
    entry!(exact_engine_api::Event::Text, { node: 1, text: String::new() });
    entry!(exact_engine_api::Event::Back);
    entry!(exact_engine_api::Event::Scroll, { node: 1, motion: ScrollMotion::Start, position: None });
    entry!(exact_scene::Observed::Scroll);
    entry!(exact_scene::Observed::Value);
    entry!(exact_scene::Observed::Composition);
    method!(
        exact_image_api::ImageObservations,
        image_sizes,
        exact_engine_images::Imaged
    );
    names
}

pub fn verify(table: &Inventory) -> Vec<String> {
    let paths = protocols();
    let known: toml::Value =
        toml::from_str(&std::fs::read_to_string(root().join("explore-runner/known.toml")).unwrap())
            .unwrap();
    let mut errors = vec![];
    let mut ids = BTreeSet::new();
    let mut covered = BTreeSet::new();
    for row in &table.row {
        let mut require = |ok: bool, why: &str| {
            if !ok {
                errors.push(format!("{}: {why}", row.id));
            }
        };
        require(ids.insert(&row.id), "duplicate row");
        require(table.family.contains_key(&row.family), "unknown family");
        covered.insert(row.family.clone());
        require(
            [
                "one-shot reply",
                "subscription",
                "clock",
                "host fact",
                "input",
                "update control",
                "durable receiver",
                "executor reply",
                "native view",
                "browser event",
                "browser reply",
            ]
            .contains(&row.kind.as_str()),
            "unknown receiving kind",
        );
        require(
            ["carried", "interface", "refused", "absent"].contains(&row.status.as_str()),
            "unknown status",
        );
        require(
            ["exclusive borrow", "queued", "unavailable"].contains(&row.in_turn.as_str()),
            "state the in-turn contract",
        );
        require(
            !row.evidence.is_empty() && !row.scope.is_empty(),
            "name code evidence and the scope",
        );
        let present = matches!(row.status.as_str(), "carried" | "interface");
        require(
            present != row.protocol.is_empty(),
            "present protocols need paths; absent protocols must not claim one",
        );
        for path in &row.protocol {
            require(
                paths.contains(path),
                &format!("unresolved Rust protocol {path}"),
            );
        }
        for finding in &row.explorer {
            require(
                known["finding"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|r| r["name"].as_str() == Some(finding)),
                "name an existing explorer finding",
            );
        }
        require(
            row.interim != "" && row.shell != "",
            "name both engines' coverage",
        );
        require(
            row.status != "refused" || row.scope.contains("M3"),
            "a named refusal needs its milestone",
        );
        require(
            present || !(row.compares.session || row.compares.generation || row.compares.owner),
            "an absent protocol compares no identity",
        );
    }
    let expected: BTreeSet<_> = [
        "Q", "A", "M", "C", "F", "B", "E", "D", "Y", "X", "N", "V", "J",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    if covered != expected || table.family.keys().cloned().collect::<BTreeSet<_>>() != expected {
        errors.push("cover exactly the thirteen inventoried families".into());
    }
    if table.family.values().sum::<usize>() != 2379 {
        errors.push("inventory must total 2379 sites".into());
    }
    let source =
        std::fs::read_to_string(root().join("llp/1177.008-the-budget-for-the-edges.research.md"))
            .unwrap();
    let total = source
        .lines()
        .find(|line| line.starts_with("| **Total** |"))
        .expect("the inventory publishes per-family totals");
    let columns: Vec<_> = total.split('|').map(str::trim).collect();
    for (i, family) in [
        "Q", "A", "M", "C", "F", "B", "E", "D", "Y", "X", "N", "V", "J",
    ]
    .iter()
    .enumerate()
    {
        if table.family.get(*family).copied() != columns[i + 2].parse().ok() {
            errors.push(format!(
                "{family}: sites differ from the inventory's own total"
            ));
        }
        // Mixed kinds are explicit in §3.1 and its qualifications. Removing just a stream
        // or presence row must fail even when the family still has a one-shot row.
        let kinds: &[&str] = match *family {
            "Q" => &["one-shot reply", "subscription"],
            "A" => &["subscription"],
            "M" => &["subscription", "one-shot reply", "native view"],
            "C" => &["clock"],
            "F" => &["host fact"],
            "B" => &["subscription", "input"],
            "E" => &["input"],
            "D" => &["update control"],
            "Y" => &["durable receiver"],
            "X" => &["executor reply", "subscription"],
            "N" => &["native view"],
            "V" => &["browser event", "subscription"],
            "J" => &["browser reply"],
            _ => unreachable!(),
        };
        for kind in kinds {
            if !table
                .row
                .iter()
                .any(|r| r.family == *family && r.kind == *kind)
            {
                errors.push(format!("{family}: missing receiving kind {kind}"));
            }
        }
    }
    errors
}

pub fn summary(table: &Inventory) -> String {
    let mut statuses = BTreeMap::<&str, usize>::new();
    let (mut session, mut generation, mut owner) = (0, 0, 0);
    for row in &table.row {
        *statuses.entry(&row.status).or_default() += 1;
        if row.status == "carried" {
            session += usize::from(row.compares.session);
            generation += usize::from(row.compares.generation);
            owner += usize::from(row.compares.owner);
        }
    }
    // Mixed families are indivisible in the source inventory. Never apportion their sites
    // to a supported subset, and never count a family twice when it has several protocols.
    let sites: usize = table
        .family
        .iter()
        .filter(|(f, _)| {
            table.row.iter().filter(|r| &r.family == *f).all(|r| {
                r.status == "carried"
                    && r.compares.session
                    && r.compares.generation
                    && r.compares.owner
            })
        })
        .map(|(_, sites)| sites)
        .sum();
    format!("rows={} carried={} interface={} refused={} absent={}; carried compares session={session} generation={generation} owner={owner}; fully compared carried families cover {sites}/2379 sites", table.row.len(), statuses.get("carried").unwrap_or(&0), statuses.get("interface").unwrap_or(&0), statuses.get("refused").unwrap_or(&0), statuses.get("absent").unwrap_or(&0))
}

#[test]
fn completion_inventory() {
    let table = load();
    let errors = verify(&table);
    assert!(errors.is_empty(), "{}", errors.join("\n"));
    println!("{}", summary(&table));
    for row in &table.row {
        println!(
            "{} {} {}: {:?}; S/G/O={}/{}/{}; interim={}; shell={}; findings={:?}",
            row.id,
            row.family,
            row.status,
            row.protocol,
            row.compares.session,
            row.compares.generation,
            row.compares.owner,
            row.interim,
            row.shell,
            row.finding
        );
    }
}

#[test]
fn seeded_missing_family_and_renamed_protocol_are_refused() {
    let table = load();
    let mut missing = table.clone();
    missing.row.retain(|r| r.family != "Y");
    assert!(verify(&missing).iter().any(|e| e.contains("thirteen")));
    let mut mixed = table.clone();
    mixed.row.retain(|r| r.id != "q-stream");
    assert!(verify(&mixed)
        .iter()
        .any(|e| e.contains("missing receiving kind subscription")));
    let mut renamed = table.clone();
    renamed
        .row
        .iter_mut()
        .find(|r| !r.protocol.is_empty())
        .unwrap()
        .protocol[0]
        .push_str("Renamed");
    assert!(verify(&renamed)
        .iter()
        .any(|e| e.contains("unresolved Rust protocol")));
    let mut total = table.clone();
    *total.family.get_mut("Q").unwrap() += 1;
    assert!(verify(&total).iter().any(|e| e.contains("2379")));
}
