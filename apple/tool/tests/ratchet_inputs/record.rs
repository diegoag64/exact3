use exact_apple_tool::{build::Product, ledger, Result};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    ops::Range,
    path::{Path, PathBuf},
};

const CAUSE: &str = "EXACT_RECORD_APPLE_BYTES";
const GROWTH: &str = "EXACT_RECORD_APPLE_GROWTH";

pub(super) struct Mode {
    cause: String,
    growth: BTreeSet<String>,
}

impl Mode {
    pub(super) fn read(names: &[&str]) -> Result<Option<Self>> {
        let setting = |name| {
            std::env::var_os(name)
                .map(|value| {
                    value
                        .into_string()
                        .map_err(|_| format!("{name} must be UTF-8"))
                })
                .transpose()
        };
        let Some(cause) = setting(CAUSE)? else {
            return Ok(None);
        };
        Self::parse(Some(&cause), setting(GROWTH)?.as_deref(), names)
    }

    pub(super) fn parse(
        cause: Option<&str>,
        growth: Option<&str>,
        names: &[&str],
    ) -> Result<Option<Self>> {
        let Some(cause) = cause else {
            return Ok(None);
        };
        let cause = cause.trim();
        if cause.is_empty() || cause.chars().any(char::is_control) {
            return Err(format!("{CAUSE} needs a nonempty, single-line cause").into());
        }
        let growth: BTreeSet<_> = growth
            .unwrap_or_default()
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        let unknown: Vec<_> = growth
            .iter()
            .filter(|name| !names.contains(&name.as_str()))
            .collect();
        if !unknown.is_empty() {
            return Err(format!(
                "{GROWTH} names products outside this check: {unknown:?}; choose from {names:?}"
            )
            .into());
        }
        Ok(Some(Self {
            cause: cause.to_owned(),
            growth,
        }))
    }
}

pub(super) const DEVICE_LIMITS: &str = "apple/ratchets.toml";
pub(super) const IMAGE_LIMITS: &str = "apple/tool/tests/images/ratchets.toml";
const LEDGER: &str = "apple/ledger.toml";

pub(super) struct Change {
    field: String,
    before: Option<String>,
    after: Option<String>,
    grows: bool,
}

impl Change {
    pub(super) fn bytes(field: impl Into<String>, before: Option<u64>, after: Option<u64>) -> Self {
        Self {
            field: field.into(),
            before: before.map(|n| n.to_string()),
            after: after.map(|n| n.to_string()),
            grows: after.unwrap_or(0) > before.unwrap_or(0),
        }
    }

    pub(super) fn text(field: &str, before: &str, after: Option<&str>) -> Self {
        Self {
            field: field.to_owned(),
            before: Some(before.to_owned()),
            after: after.map(str::to_owned),
            grows: false,
        }
    }

    pub(super) fn differs(&self) -> bool {
        self.before != self.after
    }

    pub(super) fn bytes_in(
        prefix: &str,
        before: &ledger::Ledger,
        after: &ledger::Ledger,
    ) -> Vec<Self> {
        before
            .keys()
            .chain(after.keys())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(|key| {
                Self::bytes(
                    format!("{prefix}{key}"),
                    before.get(key).copied(),
                    after.get(key).copied(),
                )
            })
            .filter(Self::differs)
            .collect()
    }
}

type Row = BTreeMap<String, toml::Spanned<u64>>;
type Rows = BTreeMap<String, Row>;

struct TomlRows {
    path: PathBuf,
    text: String,
    rows: Rows,
    edits: Vec<(Range<usize>, String)>,
}

impl TomlRows {
    fn open(root: &Path, file: &str) -> Result<Self> {
        #[derive(serde::Deserialize)]
        struct Device {
            device: Rows,
        }
        let path = root.join(file);
        let text = fs::read_to_string(&path).map_err(|e| format!("read {file}: {e}"))?;
        let rows = if file == DEVICE_LIMITS {
            toml::from_str::<Device>(&text).map(|file| file.device)
        } else {
            toml::from_str(&text)
        }
        .map_err(|e| format!("parse {file}: {e}"))?;
        Ok(Self {
            path,
            text,
            rows,
            edits: Vec::new(),
        })
    }

    fn row(&self, name: &str) -> Result<&Row> {
        self.rows
            .get(name)
            .filter(|row| !row.is_empty())
            .ok_or_else(|| {
                format!(
                    "{} has no populated {name} row; restore its baseline",
                    self.path.display()
                )
                .into()
            })
    }

    fn stage(
        &mut self,
        name: &str,
        values: &ledger::Ledger,
        why: &str,
        remove_missing: bool,
    ) -> Result<()> {
        let row = self.row(name)?;
        let mut edits = Vec::new();
        let mut added = String::new();
        for (key, &value) in values {
            if let Some(was) = row.get(key) {
                if value != *was.get_ref() {
                    let span = was.span();
                    let end = self.text[span.end..]
                        .find('\n')
                        .map_or(self.text.len(), |i| span.end + i);
                    edits.push((span.start..end, format!("{value} # why: {why}")));
                }
            } else {
                let key = toml::Value::String(key.clone());
                added.push_str(&format!("{key} = {value} # why: {why}\n"));
            }
        }
        if remove_missing {
            for was in row
                .iter()
                .filter_map(|(key, value)| (!values.contains_key(key)).then_some(value))
            {
                let span = was.span();
                let start = self.text[..span.start].rfind('\n').map_or(0, |i| i + 1);
                let end = self.text[span.end..]
                    .find('\n')
                    .map_or(self.text.len(), |i| span.end + i + 1);
                edits.push((start..end, String::new()));
            }
        }
        if !added.is_empty() {
            let last = row.values().map(|value| value.span().end).max().unwrap();
            let at = self.text[last..]
                .find('\n')
                .map_or(self.text.len(), |i| last + i + 1);
            if !self.text[..at].ends_with('\n') {
                added.insert(0, '\n');
            }
            edits.push((at..at, added));
        }
        self.edits.extend(edits);
        Ok(())
    }

    fn into_edit(mut self) -> Option<Edit> {
        if self.edits.is_empty() {
            return None;
        }
        self.edits.sort_by_key(|(span, _)| (span.start, span.end));
        let mut after = self.text.clone();
        for (span, text) in self.edits.into_iter().rev() {
            after.replace_range(span, &text);
        }
        Some(Edit {
            path: self.path,
            before: self.text,
            after,
        })
    }
}

pub(super) struct Edit {
    pub(super) path: PathBuf,
    pub(super) before: String,
    pub(super) after: String,
}

pub(super) struct Batch {
    mode: Mode,
    lock_path: PathBuf,
    ledger: TomlRows,
    limits: Option<TomlRows>,
    failures: Vec<String>,
    rows: Vec<(String, Change)>,
}

impl Batch {
    pub(super) fn open(root: &Path, mode: Mode, limits: Option<&str>) -> Result<Self> {
        Ok(Self {
            mode,
            lock_path: root.join("target/apple-ledger-record.lock"),
            ledger: TomlRows::open(root, LEDGER)?,
            limits: limits.map(|file| TomlRows::open(root, file)).transpose()?,
            failures: Vec::new(),
            rows: Vec::new(),
        })
    }

    pub(super) fn cause(&self) -> &str {
        &self.mode.cause
    }

    pub(super) fn product(
        &mut self,
        name: &str,
        product: &Product,
        mut changes: Vec<Change>,
    ) -> Result<bool> {
        let attribution = ledger::check(
            name,
            &product.ledger,
            &product.ledger,
            product.executable_bytes,
            product.bundle_bytes,
        );
        if !attribution.is_empty() {
            self.failures.extend(attribution);
            return Ok(false);
        }
        let recorded: ledger::Ledger = self
            .ledger
            .row(name)?
            .iter()
            .map(|(key, value)| (key.clone(), *value.get_ref()))
            .collect();
        let mut growth = ledger::check(
            name,
            &product.ledger,
            &recorded,
            product.executable_bytes,
            product.bundle_bytes,
        );
        let totals: ledger::Ledger = [
            ("executable_bytes".into(), product.executable_bytes),
            ("bundle_bytes".into(), product.bundle_bytes),
        ]
        .into();
        let limits = self
            .limits
            .as_mut()
            .filter(|file| file.rows.contains_key(name));
        let row = limits.as_ref().map(|file| file.row(name)).transpose()?;
        for (field, attributed) in [
            ("executable_bytes", ledger::executable_bytes(&recorded)),
            ("bundle_bytes", recorded.values().sum()),
        ] {
            let prior = if let Some(row) = row {
                let prior = row
                    .get(field)
                    .ok_or_else(|| format!("{name} is missing the {field} ceiling"))?;
                *prior.get_ref()
            } else {
                attributed
            };
            let change = Change::bytes(field, Some(prior), Some(totals[field]));
            if row.is_some() {
                changes.push(change);
            } else if change.grows {
                growth.push(field.into());
            }
        }
        let groups = Change::bytes_in("ledger.", &recorded, &product.ledger);
        growth.extend(
            changes
                .iter()
                .chain(
                    groups
                        .iter()
                        .filter(|change| change.field.starts_with("ledger.resource:")),
                )
                .filter(|change| change.grows)
                .map(|change| change.field.clone()),
        );
        changes.extend(groups);
        changes.retain(Change::differs);
        if changes.is_empty() {
            return Ok(false);
        }
        if !self.mode.growth.contains(name) && !growth.is_empty() {
            self.failures.push(format!(
                "name {name} in {GROWTH} to record its growth:\n{}",
                growth.join("\n")
            ));
            return Ok(false);
        }
        self.ledger
            .stage(name, &product.ledger, &self.mode.cause, true)?;
        if let Some(file) = limits {
            file.stage(name, &totals, &self.mode.cause, false)?;
        }
        self.rows
            .extend(changes.into_iter().map(|change| (name.to_owned(), change)));
        Ok(true)
    }

    pub(super) fn finish(self, extra: Option<Edit>) -> Result<()> {
        let _lock = self
            .lock()
            .map_err(|error| format!("lock {}: {error}", self.lock_path.display()))?;
        validate(&self.ledger.path, &self.ledger.text)?;
        if let Some(limits) = &self.limits {
            validate(&limits.path, &limits.text)?;
        }
        if let Some(edit) = &extra {
            validate(&edit.path, &edit.before)?;
        }
        let edits: Vec<_> = [
            self.ledger.into_edit(),
            self.limits.and_then(TomlRows::into_edit),
            extra,
        ]
        .into_iter()
        .flatten()
        .filter(|edit| edit.before != edit.after)
        .collect();
        for (index, edit) in edits.iter().enumerate() {
            if let Err(error) = replace(&edit.path, &edit.after) {
                let mut errors = vec![error];
                for committed in edits[..index].iter().rev() {
                    if let Err(error) = replace(&committed.path, &committed.before) {
                        errors.push(error);
                    }
                }
                return Err(errors.join("\n").into());
            }
        }
        eprintln!("| product | row | before | after |");
        eprintln!("| --- | --- | --- | --- |");
        for (product, change) in &self.rows {
            eprintln!(
                "| {product} | {} | {} | {} |",
                change.field,
                change.before.as_deref().unwrap_or("—"),
                change.after.as_deref().unwrap_or("—")
            );
        }
        let mut outcome = vec![format!(
            "recording run wrote {} changed readings; rerun without {CAUSE} to check them",
            self.rows.len()
        )];
        outcome.extend(self.failures);
        Err(outcome.join("\n").into())
    }

    fn lock(&self) -> std::io::Result<fs::File> {
        fs::create_dir_all(self.lock_path.parent().unwrap())?;
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&self.lock_path)?;
        file.lock()?;
        Ok(file)
    }
}

fn validate(path: &Path, before: &str) -> Result<()> {
    let actual = fs::read_to_string(path)
        .map_err(|error| format!("read {} while recording: {error}", path.display()))?;
    if actual == before {
        Ok(())
    } else {
        Err(format!(
            "{} changed while recording; rerun on the current rows",
            path.display()
        )
        .into())
    }
}

fn replace(path: &Path, contents: &str) -> std::result::Result<(), String> {
    use std::io::Write;
    let name = path.file_name().unwrap().to_string_lossy();
    let scratch = path.with_file_name(format!(".{name}.record-{}", std::process::id()));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&scratch)
        .map_err(|e| format!("stage {}: {e}", path.display()))?;
    let result = file
        .write_all(contents.as_bytes())
        .and_then(|_| fs::rename(&scratch, path));
    if result.is_err() {
        let _ = fs::remove_file(&scratch);
    }
    result.map_err(|e| format!("record {}: {e}", path.display()))
}
