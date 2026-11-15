//! What governs a path, as data: the documents whose headers declare it,
//! the decisions the files under it cite, the commands that judge it, and
//! its owner.

use std::collections::BTreeMap;
use std::path::Path;

use exact_diag::Range;
use serde::Serialize;
use serde_json::Value;

use crate::cite;
use crate::copied::{self, Copy, Owner};
use crate::record::{Document, Record};
use crate::tree::{self, Kind, Source};

/// How a document governs the path asked about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Scope {
    /// A pattern covers the path.
    Path,
    /// A pattern lies inside the directory asked about: it governs part of it.
    Within,
}

#[derive(Clone, Debug, Serialize)]
pub struct PropertyAnswer {
    pub id: String,
    pub statement: String,
    pub check: Option<String>,
    pub status: &'static str,
}

#[derive(Clone, Debug, Serialize)]
pub struct Governing {
    pub number: String,
    pub title: String,
    pub file: String,
    /// `full` or `stub`.
    pub status: &'static str,
    /// The `**Status:**` line as written.
    pub stated: String,
    pub scope: Scope,
    /// The patterns of its `**Governs:**` line that cover the path or lie in it.
    pub patterns: Vec<String>,
    pub supersedes: Vec<String>,
    pub superseded_by: Vec<String>,
    pub properties: Vec<PropertyAnswer>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Decision {
    pub number: String,
    pub title: String,
    pub status: &'static str,
    /// How many places cite it.
    pub sites: usize,
    /// The sections cited, in order of first citation.
    pub sections: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Check {
    pub command: String,
    /// Whether it runs in the 30 s gate; `null` when nothing records it.
    pub gate: Option<bool>,
    /// What it judges: property ids, and copy records as `copied/<file>:<path>`.
    pub judges: Vec<String>,
}

/// A cited number with no document, with every place that cites it.
#[derive(Clone, Debug)]
pub struct Unknown {
    pub number: String,
    pub sites: Vec<Range>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Answer {
    pub path: String,
    pub kind: &'static str,
    pub files_read: usize,
    /// Where the list of files read came from: `git` or `walk`.
    pub files_from: Source,
    pub documents: Vec<Governing>,
    pub decisions: Vec<Decision>,
    pub checks: Vec<Check>,
    pub owner: Value,
    #[serde(skip)]
    pub unknown: Vec<Unknown>,
    #[serde(skip)]
    pub malformed: Vec<copied::Malformed>,
}

fn text_status(doc: &Document) -> &'static str {
    if doc.stub {
        "stub"
    } else {
        "full"
    }
}

/// The documents that govern `path`, nearest first: those whose patterns
/// cover it, the most specific pattern first and a full text before a stub,
/// then those governing part of it; otherwise in number order.
pub fn governing(record: &Record, path: &str) -> Vec<Governing> {
    let mut found: Vec<(Scope, std::cmp::Reverse<usize>, bool, Governing)> = Vec::new();
    for doc in &record.documents {
        let covering: Vec<&str> = doc
            .governs
            .iter()
            .filter(|p| p.contains(path))
            .map(|p| p.text.as_str())
            .collect();
        let inside: Vec<&str> = doc
            .governs
            .iter()
            .filter(|p| p.within(path))
            .map(|p| p.text.as_str())
            .collect();
        let (scope, patterns) = match (covering.is_empty(), inside.is_empty()) {
            (false, _) => (Scope::Path, covering),
            (true, false) => (Scope::Within, inside),
            (true, true) => continue,
        };
        let nearest = match scope {
            Scope::Path => patterns.iter().map(|p| p.len()).max().unwrap_or(0),
            Scope::Within => 0,
        };
        let properties = doc
            .properties
            .iter()
            .map(|p| PropertyAnswer {
                id: p.id.clone(),
                statement: p.statement.clone(),
                check: p.check.clone(),
                status: p.status.word(),
            })
            .collect();
        found.push((
            scope,
            std::cmp::Reverse(nearest),
            doc.stub,
            Governing {
                number: doc.number.clone(),
                title: doc.title.clone(),
                file: doc.file.clone(),
                status: text_status(doc),
                stated: doc.stated.clone(),
                scope,
                patterns: patterns.into_iter().map(str::to_string).collect(),
                supersedes: doc.supersedes.clone(),
                superseded_by: doc.superseded_by.clone(),
                properties,
            },
        ));
    }
    found.sort_by_key(|f| (f.0, f.1, f.2));
    found.into_iter().map(|(_, _, _, g)| g).collect()
}

/// Every citation in `files`, grouped by number: the decisions of those the
/// record holds, in number order, and the numbers it does not.
pub fn decisions(root: &Path, record: &Record, files: &[String]) -> (Vec<Decision>, Vec<Unknown>) {
    let mut known: BTreeMap<String, Decision> = BTreeMap::new();
    let mut unknown: BTreeMap<String, Vec<Range>> = BTreeMap::new();
    for file in files {
        let Ok(bytes) = std::fs::read(root.join(file)) else {
            continue;
        };
        let Ok(text) = std::str::from_utf8(&bytes) else {
            continue;
        };
        for c in cite::scan(text) {
            match record.get(&c.number) {
                Some(doc) => {
                    let d = known.entry(c.number.clone()).or_insert_with(|| Decision {
                        number: c.number.clone(),
                        title: doc.title.clone(),
                        status: text_status(doc),
                        sites: 0,
                        sections: Vec::new(),
                    });
                    d.sites += 1;
                    if let Some(s) = c.section {
                        if !d.sections.contains(&s) {
                            d.sections.push(s);
                        }
                    }
                }
                // Vendored code is another project's and may cite that project's
                // own record, which this one does not hold.
                None if file.starts_with("vendor/") => {}
                None => unknown
                    .entry(c.number.clone())
                    .or_default()
                    .push(Range::in_text(file.as_str(), text, c.start, c.end)),
            }
        }
    }
    let unknown = unknown
        .into_iter()
        .map(|(number, sites)| Unknown { number, sites })
        .collect();
    (known.into_values().collect(), unknown)
}

/// The commands that judge `path`: each governing property's check, then
/// each copy record that touches it; one entry per command.
pub fn checks(documents: &[Governing], copies: &[Copy], path: &str) -> Vec<Check> {
    let mut out: Vec<Check> = Vec::new();
    let mut add = |command: &str, gate: Option<bool>, judges: String| match out
        .iter_mut()
        .find(|c| c.command == command)
    {
        Some(c) => {
            c.gate = c.gate.or(gate);
            if !c.judges.contains(&judges) {
                c.judges.push(judges);
            }
        }
        None => out.push(Check {
            command: command.to_string(),
            gate,
            judges: vec![judges],
        }),
    };
    for doc in documents {
        for p in &doc.properties {
            if let Some(check) = &p.check {
                add(check, None, p.id.clone());
            }
        }
    }
    for copy in copies.iter().filter(|c| c.touches(path)) {
        add(
            &copy.check,
            Some(copy.gate),
            format!("{}:{}", copy.file, copy.path),
        );
    }
    out
}

/// The whole answer for `path` (repository-relative) in the repository at
/// `root`, whose record is `record`.
pub fn answer(root: &Path, record: &Record, path: &str) -> Answer {
    let kind = Kind::of(root, path);
    let listing = tree::files(root, path);
    let files = listing.files;
    let documents = governing(record, path);
    let (decisions, unknown) = decisions(root, record, &files);
    let (copies, mut malformed) = copied::read_copies(root);
    let checks = checks(&documents, &copies, path);
    let owner = match copied::owner(root, path) {
        Owner::Absent => serde_json::json!({ "map": "absent" }),
        Owner::Entry(entry) => serde_json::json!({ "map": "owners.toml", "entry": entry }),
        Owner::Malformed(m) => {
            malformed.push(m);
            serde_json::json!({ "map": "malformed" })
        }
    };
    Answer {
        path: path.to_string(),
        kind: kind.word(),
        files_read: files.len(),
        files_from: listing.source,
        documents,
        decisions,
        checks,
        owner,
        unknown,
        malformed,
    }
}

#[cfg(test)]
mod vendored {
    use super::*;

    #[test]
    fn a_vendored_file_may_cite_a_number_this_record_lacks() {
        let dir =
            std::env::temp_dir().join(format!("exact-governs-vendored-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("vendor/other/src")).unwrap();
        std::fs::create_dir_all(dir.join("src")).unwrap();
        // Built in two parts, so this file cites no number itself.
        let cite = format!("// {} 0042 D1\n", "LLP");
        std::fs::write(dir.join("vendor/other/src/lib.rs"), &cite).unwrap();
        std::fs::write(dir.join("src/lib.rs"), &cite).unwrap();
        let record = Record::default();
        let files = vec![
            "src/lib.rs".to_string(),
            "vendor/other/src/lib.rs".to_string(),
        ];
        let (_, unknown) = decisions(&dir, &record, &files);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(unknown.len(), 1);
        assert_eq!(
            unknown[0].sites.len(),
            1,
            "only the site outside vendor/ is unknown"
        );
    }
}
