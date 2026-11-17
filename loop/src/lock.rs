//! Lock changes select the reverse dependency closure in both resolutions.
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
struct Lock {
    version: u32,
    package: Vec<Entry>,
}
#[derive(Deserialize)]
struct Entry {
    name: String,
    version: String,
    source: Option<String>,
    #[serde(default)]
    dependencies: Vec<String>,
}
pub(crate) type Graph = BTreeMap<String, BTreeSet<String>>;

pub(crate) fn graph(text: &str) -> Option<Graph> {
    let lock: Lock = toml::from_str(text).ok()?;
    if !matches!(lock.version, 3 | 4) {
        return None;
    }
    let mut rows = BTreeMap::new();
    for row in lock.package {
        let source = row.source.as_ref().map_or(String::new(), |s| format!(" ({s})"));
        let key = format!("{} {}{source}", row.name, row.version);
        if rows.insert(key, row).is_some() {
            return None;
        }
    }
    let mut graph = BTreeMap::new();
    for (key, row) in &rows {
        let mut dependencies = BTreeSet::new();
        for dependency in &row.dependencies {
            let prefix = format!("{dependency} ");
            let matches: Vec<_> =
                rows.keys().filter(|k| *k == dependency || k.starts_with(&prefix)).collect();
            if matches.len() != 1 {
                return None;
            }
            dependencies.insert(matches[0].clone());
        }
        graph.insert(key.clone(), dependencies);
    }
    Some(graph)
}

pub(crate) fn projection(text: &str, names: &BTreeSet<&str>) -> Option<String> {
    project(&graph(text)?, names)
}

pub(crate) fn project(graph: &Graph, names: &BTreeSet<&str>) -> Option<String> {
    let mut seen: BTreeSet<_> = graph
        .keys()
        .filter(|k| names.contains(k.split_whitespace().next().unwrap()))
        .cloned()
        .collect();
    loop {
        let next: BTreeSet<_> = seen
            .iter()
            .flat_map(|k| graph[k].iter().cloned())
            .chain(seen.iter().cloned())
            .collect();
        if next == seen {
            break;
        }
        seen = next;
    }
    Some(format!("{:?}", graph.iter().filter(|(k, _)| seen.contains(*k)).collect::<Vec<_>>()))
}
