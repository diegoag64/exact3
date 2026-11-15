//! Longest path-prefix ownership; the queue trusts the table on main.
use crate::{under, validate_path};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Owners {
    pub owner: Vec<Owner>,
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

    pub fn authorize(&self, paths: &[String], submitter: &str) -> Vec<String> {
        paths
            .iter()
            .filter_map(|path| match self.row(path) {
                Ok(row) if row.owner == submitter => None,
                Ok(row) => Some(format!(
                    "{path}: owners.toml row {} allows {}, submission owner is {submitter}",
                    row.path, row.owner
                )),
                Err(e) => Some(e),
            })
            .collect()
    }
}
