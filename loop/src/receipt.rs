//! Input-keyed receipts (LLP 1172.025 B1).
use crate::process::capture;
use crate::tree::digest;
use crate::under;
use crate::units::{control, Unit, Units};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Instant;

pub(crate) struct Inputs(BTreeMap<String, [String; 4]>);

impl Inputs {
    /// List each snapshot once; absent entries still distinguish tracked inputs.
    pub(crate) fn load(
        root: &Path,
        trees: &(String, String),
        deadline: Instant,
    ) -> Result<Self, String> {
        let mut entries = BTreeMap::new();
        for (side, tree) in [&trees.0, &trees.1].into_iter().enumerate() {
            let listing =
                capture(root, &["git", "ls-tree", "-r", "-z", tree], &[], Some(deadline))?;
            for entry in listing.split('\0').filter(|e| !e.is_empty()) {
                let (header, path) = entry.split_once('\t').ok_or("invalid git ls-tree entry")?;
                let header: Vec<_> = header.split_whitespace().collect();
                if header.len() != 3 {
                    return Err("invalid git ls-tree header".into());
                }
                let entry = entries
                    .entry(path.to_string())
                    .or_insert_with(|| std::array::from_fn(|_| "absent".to_string()));
                entry[side * 2] = header[2].to_string();
                entry[side * 2 + 1] = header[0].to_string();
            }
        }
        Ok(Self(entries))
    }

    pub(crate) fn key(
        &self,
        units: &Units,
        unit: &Unit,
        command: &str,
        tools: &str,
        prose: &impl Fn(&str) -> bool,
    ) -> String {
        let reads = units.reads(unit);
        // Key inputs and selection reasons share their predicate:
        // a path with no declared reader is everyone's input.
        let entries = self
            .0
            .iter()
            .filter(|(path, _)| control(path) || reads(path) || units.undeclared(path, prose));
        let bytes = entries.flat_map(|(path, entries)| {
            std::iter::once(path.as_bytes()).chain(entries.iter().map(|e| e.as_bytes()))
        });
        // Hourly never reads or writes receipts: it catches reads outside the declared set.
        digest(
            [b"unit-inputs-v2".as_slice(), command.as_bytes(), tools.as_bytes()]
                .into_iter()
                .chain(bytes),
        )
    }
}

impl Units {
    pub(crate) fn reads<'a>(&'a self, unit: &'a Unit) -> impl Fn(&str) -> bool + 'a {
        let mut packages = BTreeSet::new();
        if let Some(package) = &unit.package {
            packages.insert(package.as_str());
            if unit.block_on_dependency_change {
                packages.extend(self.closure(package));
            }
        }
        let declared = packages.iter().flat_map(|p| self.inputs.get(*p).into_iter().flatten());
        let paths: BTreeSet<_> = unit.paths.iter().chain(declared).collect();
        move |path| {
            unit.source.as_deref() == Some(path)
                || paths.iter().any(|p| *p == "." || under(path, p))
                || self.owner(path).is_some_and(|o| packages.contains(o))
        }
    }
}
