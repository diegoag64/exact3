//! Input-keyed receipts (LLP 1172.025 B1).
use crate::process::capture;
use crate::tree::digest;
use crate::under;
use crate::units::{control, Unit, Units};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Instant;

pub(crate) struct Inputs {
    entries: BTreeMap<String, [String; 6]>,
    tables: BTreeMap<String, toml::Value>,
}

impl Inputs {
    /// List each snapshot once; absent entries still distinguish tracked inputs.
    pub(crate) fn load(
        root: &Path,
        trees: &(String, String),
        deadline: Instant,
        base: &str,
    ) -> Result<Self, String> {
        let mut entries = BTreeMap::new();
        let mut tables = BTreeMap::new();
        for (side, tree) in [trees.0.as_str(), trees.1.as_str(), base].into_iter().enumerate() {
            let listing =
                capture(root, &["git", "ls-tree", "-r", "-z", tree], &[], Some(deadline))?;
            for entry in listing.split('\0').filter(|e| !e.is_empty()) {
                let (header, path) = entry.split_once('\t').ok_or("invalid git ls-tree entry")?;
                if side == 2 && !partial(path) {
                    continue;
                }
                let header: Vec<_> = header.split_whitespace().collect();
                if header.len() != 3 {
                    return Err("invalid git ls-tree header".into());
                }
                let entry = entries
                    .entry(path.to_string())
                    .or_insert_with(|| std::array::from_fn(|_| "absent".to_string()));
                if partial(path) && !tables.contains_key(header[2]) {
                    let text = capture(
                        root,
                        &["git", "cat-file", "blob", header[2]],
                        &[],
                        Some(deadline),
                    )?;
                    let table = toml::from_str(&text).unwrap_or(toml::Value::String(text));
                    tables.insert(header[2].to_string(), table);
                }
                entry[side * 2] = header[2].to_string();
                entry[side * 2 + 1] = header[0].to_string();
            }
        }
        Ok(Self { entries, tables })
    }

    pub(crate) fn key(
        &self,
        units: &Units,
        unit: &Unit,
        command: &str,
        tools: &str,
        prose: &impl Fn(&str) -> bool,
    ) -> String {
        let mut parts = vec![
            "unit-inputs-v6".into(),
            command.into(),
            tools.into(),
            unit.budget_ms.unwrap().to_string(),
        ];
        for (path, entries) in &self.entries {
            let values: Vec<_> =
                entries[..4].chunks(2).map(|e| self.reading(units, unit, path, e, prose)).collect();
            if values.iter().any(Option::is_some) {
                parts.push(format!("{path}{values:?}"));
            }
        }
        digest(parts.iter().map(|p| p.as_bytes()))
    }

    fn reading(
        &self,
        units: &Units,
        unit: &Unit,
        path: &str,
        entry: &[String],
        prose: &impl Fn(&str) -> bool,
    ) -> Option<String> {
        if partial(path) {
            return self
                .tables
                .get(&entry[0])
                .and_then(|t| units.reads(unit, path, Some(t)))
                .map(|v| format!("{}{v}", entry[1]));
        }
        (control(path) || units.reads(unit, path, None).is_some() || units.undeclared(path, prose))
            .then(|| format!("{entry:?}"))
    }

    pub(crate) fn changed_readers(&self, units: &Units) -> BTreeMap<String, Vec<bool>> {
        self.entries
            .iter()
            .filter(|(p, _)| partial(p))
            .map(|(path, e)| {
                (
                    path.clone(),
                    units
                        .units
                        .iter()
                        .map(|u| {
                            self.reading(units, u, path, &e[..2], &|_| false)
                                != self.reading(units, u, path, &e[4..], &|_| false)
                        })
                        .collect(),
                )
            })
            .collect()
    }
}

pub(crate) fn partial(path: &str) -> bool {
    ["Cargo.lock", "Cargo.toml", "loop/tables/units.toml"].contains(&path)
        || path.starts_with("copied/") && path.ends_with(".toml")
}

impl Units {
    pub(crate) fn command_packages<'a>(&'a self, unit: &'a Unit) -> BTreeSet<&'a str> {
        let mut packages: BTreeSet<_> = unit.package.as_deref().into_iter().collect();
        let words: Vec<_> = unit.check.split_whitespace().collect();
        packages
            .extend(words.windows(2).filter(|w| matches!(w[0], "-p" | "--package")).map(|w| w[1]));
        packages.extend(unit.paths.iter().filter_map(|p| self.owner(p)));
        packages
    }
    pub(crate) fn declaration_rows<'a>(unit: &'a Unit, rows: &'a [(String, toml::Value)]) -> impl Iterator<Item = &'a (String, toml::Value)> {
        rows.iter().filter(move |(_, r)| ["check", "package", "prepare"].map(|k| r.get(k).and_then(|v| v.as_str()))
            == [Some(unit.check.as_str()), unit.package.as_deref(), unit.prepare.as_deref()])
    }
    // Selection and receipt keys read this projection. Hourly runs every unit
    // without receipts, catching a read wrongly excluded by this narrowing.
    pub(crate) fn reads(
        &self,
        unit: &Unit,
        path: &str,
        table: Option<&toml::Value>,
    ) -> Option<String> {
        if let Some(value) = table.filter(|_| partial(path)) {
            if unit.whole_tables {
                return Some(value.to_string());
            }
            if let Some(raw) = value.as_str() {
                return Some(raw.into());
            }
            let packages = self.command_packages(unit);
            if path == "Cargo.lock" {
                return Some(
                    crate::lock::projection(&toml::to_string(value).unwrap(), &packages)
                        .unwrap_or_else(|| value.to_string()),
                );
            }
            if path == "Cargo.toml" {
                let mut globals = value.as_table().cloned().unwrap_or_default();
                let mut workspace = globals
                    .remove("workspace")
                    .and_then(|v| v.as_table().cloned())
                    .unwrap_or_default();
                let members = workspace.remove("members");
                let excluded = workspace.remove("exclude");
                workspace.remove("default-members");
                let names = |rows: Option<toml::Value>| {
                    rows.and_then(|v| v.as_array().cloned())
                        .unwrap_or_default()
                        .into_iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect::<BTreeSet<_>>()
                };
                let (members, excluded) = (names(members), names(excluded));
                // A globbed membership declaration conservatively reads the manifest.
                if members.iter().chain(&excluded).any(|p| p.contains(['*', '?', '['])) {
                    return Some(value.to_string());
                }
                let membership: Vec<_> = packages
                    .iter()
                    .filter_map(|p| {
                        self.packages.get(*p).map(|v| {
                            (*p, members.contains(&v.directory) && !excluded.contains(&v.directory))
                        })
                    })
                    .collect();
                let closure: BTreeSet<_> = packages
                    .iter()
                    .flat_map(|p| self.closure(p))
                    .chain(packages.iter().copied())
                    .collect();
                let keys: BTreeSet<_> = closure
                    .iter()
                    .filter_map(|p| self.packages.get(*p))
                    .flat_map(|p| p.workspace_keys.iter().map(String::as_str))
                    .collect();
                let dependencies = workspace
                    .remove("dependencies")
                    .and_then(|v| v.as_table().cloned())
                    .unwrap_or_default();
                let dependencies: Vec<_> =
                    dependencies.iter().filter(|(k, _)| keys.contains(k.as_str())).collect();
                return Some(format!("{globals:?}{workspace:?}{membership:?}{dependencies:?}"));
            }
            let mut declarations = Vec::new();
            crate::units::visit("", value, &mut declarations);
            let mut rows: Vec<_> = Self::declaration_rows(unit, &declarations).map(|(_, r)| r.to_string()).collect();
            rows.sort();
            let global = if path == "loop/tables/units.toml" {
                let mut global = value.as_table().cloned().unwrap_or_default();
                global.remove("unit");
                (!global.is_empty()).then(|| toml::Value::Table(global).to_string())
            } else {
                None
            };
            return (!rows.is_empty() || global.is_some()).then(|| format!("{global:?}{rows:?}"));
        }
        let mut packages = BTreeSet::new();
        if let Some(package) = &unit.package {
            packages.insert(package.as_str());
            if unit.block_on_dependency_change {
                packages.extend(self.closure(package));
            }
        }
        let declared = packages.iter().flat_map(|p| self.inputs.get(*p).into_iter().flatten());
        let explicit = unit.paths.iter().chain(declared).any(|p| {
            (p.as_str() != "." || !["pieces.toml", "owners.toml"].contains(&path))
                && (*p == "." || under(path, p))
        });
        (unit.source.as_deref() == Some(path)
            || explicit
            || self.owner(path).is_some_and(|o| packages.contains(o)))
        .then(String::new)
    }
}
