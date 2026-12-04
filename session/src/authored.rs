//! Source snapshots and the declaration a selection follows (LLP 1172.020 E7).
use contract_syntax::{Attr, Expr, Node, Span};
use exact_session_host::selection::{Identity, Place, StaleSelection};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

/// The design currently selected by the app manifest or its entry's default.
pub fn design_path(app: &Path) -> Option<PathBuf> {
    contract::design_path(&app.join("app.contract"))
}

#[derive(Clone)]
pub struct Sources {
    root: PathBuf,
    design: Option<String>,
    files: BTreeMap<String, File>,
    revision: String,
}

#[derive(Clone)]
struct File {
    path: PathBuf,
    text: Option<Arc<str>>,
    revision: String,
}

impl File {
    fn new(path: PathBuf, bytes: &[u8]) -> Self {
        Self {
            path,
            text: std::str::from_utf8(bytes).ok().map(Arc::from),
            revision: exact_session_host::revision_of(&[], bytes),
        }
    }
}

impl Sources {
    pub fn read(app: &Path) -> Result<Self, String> {
        let root = app.canonicalize().map_err(|e| e.to_string())?;
        let mut sources = Self::read_in(&root, &[], |_| true, |error| error.to_string())?;
        if let Some(path) = design_path(&root) {
            sources.design = Some(
                sources
                    .name_at(&path)
                    .ok_or_else(|| {
                        format!(
                            "The selected design {} is absent from the source graph.",
                            path.display()
                        )
                    })?
                    .into(),
            );
        }
        Ok(sources)
    }

    pub(crate) fn read_contracts(
        root: &Path,
        overlays: &[(PathBuf, String)],
        refuse: impl Fn(contract::CompileError) -> String,
    ) -> Result<Self, String> {
        Self::read_in(root, overlays, is_contract, refuse)
    }

    fn read_in(
        root: &Path,
        overlays: &[(PathBuf, String)],
        includes: impl Fn(&Path) -> bool,
        refuse: impl Fn(contract::CompileError) -> String,
    ) -> Result<Self, String> {
        let graph = contract::with_contract_texts(overlays.to_vec(), || {
            contract::source_graph(&root.join("app.contract"))
        });
        if let Some(error) = graph.errors.into_iter().next() {
            return Err(refuse(error));
        }
        let mut files: BTreeMap<String, File> = BTreeMap::new();
        for (index, source) in graph.sources.into_iter().enumerate() {
            let path = source.path;
            if matches!(
                source.origin,
                contract::Origin::Builtin | contract::Origin::Pinned(_)
            ) || !includes(&path)
            {
                continue;
            }
            let name = if index == 0 {
                "app.contract".into()
            } else {
                source_name(&path, &source.origin, root)?
            };
            let file = if let Some((_, text)) = overlays.iter().find(|(file, _)| *file == path) {
                File::new(path, text.as_bytes())
            } else {
                let bytes = std::fs::read(&path).map_err(|error| {
                    if is_contract(&path) {
                        refuse(contract::CompileError {
                            pass: "use",
                            id: "contract-unreadable".into(),
                            message: error.to_string(),
                            span: Span::default(),
                            file: Some(path.as_path().into()),
                            related: Box::new([]),
                        })
                    } else {
                        format!("{name}: {error}; restore this source before reopening")
                    }
                })?;
                File::new(path, &bytes)
            };
            if let Some(previous) = files.get(&name) {
                if previous.path != file.path {
                    return Err(format!(
                        "{name}: two sources have this public name; give their packages distinct names"
                    ));
                }
            }
            files.insert(name, file);
        }
        let revision = Self::graph_revision(&files);
        Ok(Self {
            root: root.into(),
            design: None,
            files,
            revision,
        })
    }

    pub(crate) fn contracts(&self) -> impl Iterator<Item = (&str, &Path, Option<&str>)> {
        self.files
            .get_key_value("app.contract")
            .into_iter()
            .chain(
                self.files
                    .iter()
                    .filter(|(name, _)| name.as_str() != "app.contract"),
            )
            .filter(|(_, file)| is_contract(&file.path))
            .map(|(name, file)| (name.as_str(), file.path.as_path(), file.text.as_deref()))
    }

    pub fn name_at(&self, path: &Path) -> Option<&str> {
        self.files
            .iter()
            .find_map(|(name, file)| (file.path == path).then_some(name.as_str()))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn app_design(&self) -> Result<Option<(&Path, &str)>, String> {
        let Some(name) = self.design.as_deref() else {
            return Ok(None);
        };
        let file = &self.files[name];
        let text = file
            .text
            .as_deref()
            .ok_or_else(|| format!("The selected design {name} is not UTF-8. Restore it."))?;
        Ok(Some((&file.path, text)))
    }

    pub fn local_imports(&self) -> Result<BTreeMap<PathBuf, String>, String> {
        self.contracts()
            .filter(|(name, path, _)| *name != "app.contract" && path.starts_with(&self.root))
            .map(|(name, path, text)| {
                let text = text.ok_or_else(|| format!("{name} is not UTF-8; repair the source"))?;
                Ok((path.to_owned(), text.to_owned()))
            })
            .collect()
    }

    fn graph_revision(files: &BTreeMap<String, File>) -> String {
        let bytes = |name| {
            files
                .get(name)
                .and_then(|file| file.text.as_deref())
                .unwrap_or("")
                .as_bytes()
        };
        let base = exact_session_host::revision_of(bytes("app.forma"), bytes("app.contract"));
        let additional = files
            .iter()
            .filter(|(name, _)| !matches!(name.as_str(), "app.forma" | "app.contract"));
        let mut graph = additional.peekable();
        if graph.peek().is_none() {
            return base;
        }
        let revision = graph.fold(crate::digest(0, base.as_bytes()), |hash, (name, file)| {
            let hash = crate::digest(hash, &(name.len() as u64).to_le_bytes());
            let hash = crate::digest(hash, name.as_bytes());
            crate::digest(hash, file.revision.as_bytes())
        });
        format!("{revision:016x}")
    }

    pub fn revision(&self) -> &str {
        &self.revision
    }

    pub fn accept(&mut self, name: &str, text: &str) {
        let name = if name == "app.forma" {
            self.design.as_deref().unwrap_or(name)
        } else {
            name
        };
        let path = self
            .files
            .get(name)
            .map_or_else(|| self.root.join(name), |file| file.path.clone());
        self.files
            .insert(name.into(), File::new(path, text.as_bytes()));
        self.revision = Self::graph_revision(&self.files);
    }

    /// Check the held inputs. The staged writer checks the file it will replace.
    pub fn check_files_except(&self, edited: Option<&str>) -> Result<(), String> {
        for (name, file) in &self.files {
            if edited == Some(name) {
                continue;
            }
            if !is_contract(&file.path)
                && self.design.as_ref() != Some(name)
                && file.path.extension().is_none_or(|ext| ext != "forma")
            {
                continue;
            }
            let bytes = std::fs::read(&file.path).map_err(|error| {
                format!("{name}: {error}; restore this source before editing or reopening")
            })?;
            let same = match file.text.as_deref() {
                Some(text) => bytes == text.as_bytes(),
                None => exact_session_host::revision_of(&[], &bytes) == file.revision,
            };
            if !same {
                return Err(format!(
                    "{name} changed since the page was published; reopen it before editing"
                ));
            }
        }
        Ok(())
    }

    pub fn verify(&self, revision: &str, file: &str) -> Result<(), String> {
        if self.revision == revision {
            return Ok(());
        }
        Err(format!(
            "{file}: the publication's source graph changed from {revision} to {}; reopen the app before reading its source",
            self.revision
        ))
    }

    pub fn text(&self, file: &str) -> Option<&str> {
        self.files.get(file)?.text.as_deref()
    }

    pub(crate) fn file_revision(&self, file: &str) -> Option<&str> {
        if file.starts_with("exact:") {
            return Some("builtin");
        }
        self.files.get(file).map(|file| file.revision.as_str())
    }

    pub fn identity(
        &self,
        place: Place,
        keys: Vec<String>,
        test_id: Option<&str>,
    ) -> Option<Identity> {
        let revision = self.file_revision(&place.file)?.into();
        let anchor = test_id.and_then(|id| {
            let (actual, kind) = self.literal(id)?;
            (actual == place).then(|| (id.into(), kind))
        });
        Some(Identity {
            place,
            revision,
            keys,
            anchor,
        })
    }

    pub fn resolve(&self, identity: &Identity) -> Result<Place, StaleSelection> {
        let revision = self
            .file_revision(&identity.place.file)
            .unwrap_or("missing");
        if revision == identity.revision {
            return Ok(identity.place.clone());
        }
        if let Some((id, kind)) = &identity.anchor {
            if let Some((place, actual)) = self.literal(id) {
                if actual == *kind {
                    return Ok(place);
                }
            }
        }
        Err(StaleSelection::new(identity, revision))
    }

    /// Find a literal id in the authored graph, including declarations that never mount.
    fn literal(&self, id: &str) -> Option<(Place, String)> {
        let mut found = None;
        for (name, _, text) in self.contracts() {
            let text = text?;
            let parsed = contract_syntax::parse(text).ok()?;
            for (span, attr) in test_ids(&parsed) {
                if !matches!(&attr.value, Expr::Str(value, _) if value == id) {
                    continue;
                }
                if found.is_some() {
                    return None;
                }
                let end = parsed.names.extents.get(&span).unwrap_or(&span);
                let start = offset(text, span.line, span.col);
                let tag_end = offset(text, span.line, span.end_col);
                let kind = text.get(start as usize..tag_end as usize)?;
                found = Some((
                    Place {
                        file: name.into(),
                        start,
                        end: offset(text, end.line, end.end_col),
                    },
                    kind.to_owned(),
                ));
            }
        }
        found
    }
}

fn is_contract(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext == "contract")
}

pub(crate) fn test_ids(file: &contract_syntax::File) -> impl Iterator<Item = (Span, &Attr)> {
    file.components
        .iter()
        .chain(&file.members)
        .flat_map(|component| Node::walk(&component.view))
        .filter_map(|node| {
            let Node::Element { attrs, span, .. } = node else {
                return None;
            };
            let attr = attrs
                .iter()
                .find(|attr| attr.written && attr.name == "testId")?;
            Some((*span, attr))
        })
}

/// Match the compiler's public identity for reached package files.
fn source_name(path: &Path, origin: &contract::Origin, app: &Path) -> Result<String, String> {
    let package = match origin {
        contract::Origin::Package { root, .. } => Some(root.as_path()),
        _ => None,
    };
    let relative = |root: &Path| {
        path.strip_prefix(root)
            .ok()
            .map(|rest| rest.to_string_lossy().replace('\\', "/"))
    };
    for dir in path.ancestors().skip(1) {
        if !package.is_some_and(|root| dir.starts_with(root)) && app.starts_with(dir) {
            break;
        }
        if let Ok(text) = std::fs::read_to_string(dir.join("package.json")) {
            if let Ok(manifest) = serde_json::from_str::<serde_json::Value>(&text) {
                if let (Some(name), Some(rest)) = (manifest["name"].as_str(), relative(dir)) {
                    return Ok(format!("{name}/{rest}"));
                }
            }
        }
        if package == Some(dir) {
            break;
        }
    }
    relative(app).ok_or_else(|| {
        "an app source lacks a public name; name its package before reopening".into()
    })
}

fn offset(text: &str, line: u32, column: u32) -> u32 {
    text.split_inclusive('\n')
        .take(line as usize - 1)
        .map(str::len)
        .sum::<usize>() as u32
        + column
        - 1
}

/// A checked single literal replacement or attribute insertion.
pub struct Shift {
    file: String,
    before: String,
    after: String,
    start: u32,
    end: u32,
    delta: i64,
}

impl Shift {
    pub fn range(before: &str, span: Span) -> [u32; 2] {
        [
            offset(before, span.line, span.col),
            offset(before, span.line, span.end_col),
        ]
    }

    pub fn new(file: &str, before: &str, after: &str, [start, end]: [u32; 2]) -> Self {
        let revision = |text: &str| exact_session_host::revision_of(&[], text.as_bytes());
        Self {
            file: file.into(),
            before: revision(before),
            after: revision(after),
            start,
            end,
            delta: after.len() as i64 - before.len() as i64,
        }
    }

    pub fn apply(&self, identity: &mut Identity) -> Result<(), StaleSelection> {
        self.move_place(identity, &self.before, &self.after, self.end, self.delta)
    }

    pub fn revert(&self, identity: &mut Identity) -> Result<(), StaleSelection> {
        self.move_place(
            identity,
            &self.after,
            &self.before,
            (i64::from(self.end) + self.delta) as u32,
            -self.delta,
        )
    }

    fn move_place(
        &self,
        identity: &mut Identity,
        before: &str,
        after: &str,
        end: u32,
        delta: i64,
    ) -> Result<(), StaleSelection> {
        let place = &mut identity.place;
        if place.file != self.file || identity.revision != before {
            return Ok(());
        }
        if self.start < end && self.start <= place.start && place.end <= end {
            return Err(StaleSelection::new(identity, after));
        }
        if place.start >= end {
            place.start = (i64::from(place.start) + delta) as u32;
        }
        if place.end >= end {
            place.end = (i64::from(place.end) + delta) as u32;
        }
        identity.revision = after.into();
        Ok(())
    }
}
