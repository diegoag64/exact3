//! Longest path-prefix ownership; the queue trusts the table on main.
use crate::{under, validate_path};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

type Rows = Vec<(String, String)>;
type PackagePath<'a> = &'a dyn Fn(&str) -> Option<String>;

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Owners {
    pub owner: Vec<Owner>,
    #[serde(default)]
    pub shared: Vec<Shared>,
}
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Shared {
    file: String,
    array: String,
    key: String,
}
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Owner {
    pub path: String,
    pub owner: String,
    /// Prose no unit reads: a change to it alone selects no unit.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub prose: bool,
}

impl Owners {
    pub(crate) fn shared_file(&self, file: &str) -> bool {
        self.shared.iter().any(|s| s.matches(file))
    }
    pub fn parse(text: &str) -> Result<Self, String> {
        let owners: Self = toml::from_str(text).map_err(|e| format!("owners.toml: {e}"))?;
        let mut seen = BTreeSet::new();
        for row in &owners.owner {
            validate_path(&row.path)?;
            if row.owner.trim().is_empty() || !seen.insert(&row.path) {
                return Err(format!("owners.toml: empty owner or duplicate row {}", row.path));
            }
        }
        Ok(owners)
    }

    pub fn row(&self, path: &str) -> Result<&Owner, String> {
        self.owner.iter().filter(|r| under(path, &r.path)).max_by_key(|r| r.path.len()).ok_or_else(
            || format!("owners.toml: no owner row allows {path}; add its owner before submitting"),
        )
    }

    pub fn coverage<'a>(&self, paths: impl IntoIterator<Item = &'a str>) -> Vec<String> {
        paths.into_iter().filter_map(|path| self.row(path).err()).collect()
    }

    pub(crate) fn authorize(
        &self,
        file: &str,
        before: &str,
        after: &str,
        package: impl Fn(&str, bool) -> Option<String>,
    ) -> Result<Vec<(String, String)>, String> {
        let mut paths = vec![(file.to_string(), file.to_string())];
        if let Some(spec) = self.shared.iter().find(|s| s.matches(file)) {
            if spec.key == "package" {
                for (text, old) in [(before, true), (after, false)] {
                    if let Ok(table) = toml::from_str::<toml::Value>(text) {
                        for (i, row) in table
                            .get(&spec.array)
                            .and_then(|v| v.as_array())
                            .into_iter()
                            .flatten()
                            .enumerate()
                        {
                            if let Some(name) = row.get("package").and_then(|v| v.as_str()) {
                                if package(name, old).is_none() {
                                    return Err(format!("ownership: {file}#{}[{i}]: package {name:?} does not resolve in the {} revision; correct its package or manifest", spec.array, if old {"base"} else {"submitted"}));
                                }
                            }
                        }
                    }
                }
            }
            if let Some(rows) =
                spec.changes(before, after, &|n| package(n, true), &|n| package(n, false))
            {
                paths =
                    rows.into_iter().map(|p| (format!("{file}#{}[{p}]", spec.array), p)).collect();
            }
        }
        Ok(paths
            .into_iter()
            .map(|(label, path)| match self.row(&path) {
                Ok(row) => (
                    format!("{label}: owners.toml row {} allows {}", row.path, row.owner),
                    row.owner.clone(),
                ),
                Err(reason) => (format!("{label}: {reason}"), String::new()),
            })
            .collect())
    }
}

impl Shared {
    fn matches(&self, file: &str) -> bool {
        self.file.split_once('*').map_or(self.file == file, |(a, b)| {
            file.strip_prefix(a).and_then(|s| s.strip_suffix(b)).is_some_and(|s| !s.contains('/'))
        })
    }

    fn changes(
        &self,
        before: &str,
        after: &str,
        old_package: PackagePath<'_>,
        new_package: PackagePath<'_>,
    ) -> Option<Vec<String>> {
        let (old_prefix, old) = self.rows(before, old_package)?;
        let (new_prefix, new) = self.rows(after, new_package)?;
        if old_prefix != new_prefix {
            return None;
        }
        // Insertions and removals preserve the relative order of surviving rows.
        let mut unmatched: Vec<_> = new.iter().enumerate().collect();
        let mut pairs: Vec<(usize, usize)> = Vec::new();
        let (mut old_dirty, mut new_dirty) = (vec![true; old.len()], vec![true; new.len()]);
        for (index, row) in old.iter().enumerate() {
            if let Some(i) = unmatched
                .iter()
                .position(|(_, r)| r.0 == row.0 && r.1.lines().next() == row.1.lines().next())
            {
                let (position, next) = unmatched.remove(i);
                if pairs.last().is_some_and(|(_, previous)| position < *previous) {
                    return None;
                }
                old_dirty[index] = row.1.trim_end() != next.1.trim_end();
                new_dirty[position] = old_dirty[index];
                pairs.push((index, position));
            }
        }
        let mut changed: BTreeSet<_> = old
            .iter()
            .zip(&old_dirty)
            .chain(new.iter().zip(&new_dirty))
            .filter(|(_, dirty)| **dirty)
            .map(|(row, _)| row.0.clone())
            .collect();
        // A changed separator belongs to a changed row on either side of it.
        for (a, b) in pairs {
            if old[a] != new[b]
                && !old_dirty.get(a + 1).copied().unwrap_or(false)
                && !new_dirty.get(b + 1).copied().unwrap_or(false)
            {
                changed.insert(old[a].0.clone());
            }
        }
        Some(changed.into_iter().collect())
    }

    fn rows(&self, text: &str, package: PackagePath<'_>) -> Option<(String, Rows)> {
        let mut table: toml::Table = toml::from_str(text).ok()?;
        let value = table.remove(&self.array).unwrap_or(toml::Value::Array(Vec::new()));
        let rows = value.as_array()?;
        let header = format!("[[{}]]", self.array);
        let mut outside = toml::to_string(&table).ok()?;
        let mut chunks = Vec::<String>::new();
        let mut active = false;
        for line in text.split_inclusive('\n') {
            let declaration = line.split('#').next()?.trim();
            if declaration == header {
                chunks.push(String::new());
                active = true;
            } else if declaration.starts_with('[')
                && !declaration.starts_with(&format!("[[{}.", self.array))
            {
                active = false;
            }
            let target = if active { chunks.last_mut()? } else { &mut outside };
            target.push_str(line);
        }
        if chunks.len() != rows.len() {
            return None;
        }
        let mut result = Vec::new();
        for (i, row) in rows.iter().enumerate() {
            let row = row.as_table()?;
            let known = match self.array.as_str() {
                "unit" => crate::units::KEYS.to_string(),
                "owner" => "path owner prose".into(),
                "piece" => {
                    "path check seeded interface interim ceiling grow exception reason".into()
                }
                "copy" => row.keys().cloned().collect::<Vec<_>>().join(" "),
                _ => return None,
            };
            if row.keys().any(|k| !known.split_whitespace().any(|key| key == k)) {
                return None;
            }
            let path = if self.key == "package" {
                match row.get("package").and_then(|p| p.as_str()) {
                    Some(name) => package(name)?,
                    None => row.get("paths")?.as_array()?.first()?.as_str()?.to_string(),
                }
            } else {
                row.get(&self.key)?.as_str()?.to_string()
            };
            validate_path(&path).ok()?;
            result.push((path, format!("{row:?}\n{}", chunks[i])));
        }
        Some((outside, result))
    }
}
