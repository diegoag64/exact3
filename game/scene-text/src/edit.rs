//! A value rewritten in place by its path (LLP 1183.012 V7): `Daylight/clear/sun`
//! is a row type, a row's key, and fields by name or items by index, down to a
//! value written in the text. Only that value's characters are replaced, so
//! comments, order and spacing are kept; a field left out of a record that is
//! itself written is the one insertion. The result is checked before it is
//! returned.

use crate::lex::lex;
use crate::parse::{alone, parse, Kind, Name, Value, V};
use crate::{scene, Desc, Diagnostic, Seed, Seeds};
use exact_game_core::authoring::Role;
use std::fmt;

/// Files as a check takes them: each a name and its text.
type Files = [(String, String)];

/// Why a path names no characters to rewrite, or that the result does not
/// check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unwritable {
    /// The path is not a row type, a key and steps, each nonempty.
    Path,
    /// The new value is not one value of K2's grammar and nothing more.
    Value,
    /// No file writes a block of the row type, or the block no row of the key.
    Missing,
    /// A field of a record that is itself left out.
    LeftOut,
    /// An index past a list's last item: a list that grows.
    Grows,
    /// A step into a variant's payload, an option's value or a turn.
    Variant,
    /// A step the value has no place for: a name into a list or by position,
    /// an index into a record, anything into a word.
    Step,
    /// The rewritten text does not check.
    Refused,
}

/// Each reason's code, and what a refusal says of its path.
const SAID: [(&str, &str); 8] = [
    (
        "path",
        "is not a row type, a key, and fields or indices, joined by `/`",
    ),
    ("value", "is given a text that is not one value alone"),
    ("missing", "names a row no file writes: write the row first"),
    (
        "left-out",
        "is in a record left out of the text: write the record first",
    ),
    (
        "grows",
        "is past the end of its list: a list grows in the text",
    ),
    (
        "variant",
        "is in a variant's payload: rewrite the variant whole",
    ),
    ("step", "steps into a value that has no such field or item"),
    ("refused", "would not check:"),
];

/// A rewrite refused: its path, why, and the checker's own refusals of the
/// rewritten text where it did not check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub path: String,
    pub why: Unwritable,
    pub refusals: Vec<Diagnostic>,
}

impl Refusal {
    /// The reason as a short code a caller branches on.
    pub fn code(&self) -> &'static str {
        SAID[self.why as usize].0
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "`{}` {}", self.path, SAID[self.why as usize].1)?;
        self.refusals.iter().try_for_each(|d| write!(f, "\n{d}"))
    }
}

/// A rewrite: the file it is in, that file's new text, the bytes it replaced
/// in the old text, and what they held (none for an insertion).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rewritten {
    pub file: usize,
    pub text: String,
    pub span: (usize, usize),
    pub was: Option<String>,
}

/// Where a path's value goes: the bytes it replaces, and for an insertion the
/// separator written before it.
type Place = ((usize, usize), Option<&'static str>);

fn refusal(path: &str, why: Unwritable) -> Refusal {
    let path = path.into();
    Refusal {
        path,
        why,
        refusals: Vec::new(),
    }
}

/// Validates a path before any lookup or splice and gives indices one spelling.
pub fn canonical_path(path: &str) -> Result<String, Refusal> {
    let mut steps: Vec<String> = path.split('/').map(String::from).collect();
    let valid = steps.len() >= 2
        && steps[0].split("::").all(crate::parse::is_ident)
        && crate::parse::is_key(&steps[1], Seeds::default());
    if !valid {
        return Err(refusal(path, Unwritable::Path));
    }
    for step in &mut steps[2..] {
        if let Ok(i) = step.parse::<usize>() {
            if !step.bytes().all(|c| c.is_ascii_digit()) {
                return Err(refusal(path, Unwritable::Path));
            }
            *step = i.to_string();
        } else if !crate::parse::is_ident(step) {
            return Err(refusal(path, Unwritable::Path));
        }
    }
    Ok(steps.join("/"))
}

/// The file a path's value is in, and its text there: none where the field is
/// left out of a written record.
pub fn value_at(files: &Files, path: &str) -> Result<(usize, Option<String>), Refusal> {
    let (file, ((a, b), insert)) =
        find(files, path, Seeds::default()).map_err(|w| refusal(path, w))?;
    Ok((file, insert.is_none().then(|| files[file].1[a..b].into())))
}

/// The files' texts with the value at `path` replaced by `value`, checked
/// against `desc` with every other file as it is.
pub fn rewrite(desc: &Desc, files: &Files, path: &str, value: &str) -> Result<Rewritten, Refusal> {
    rewrite_with(desc, files, path, value, Seeds::default())
}

fn rewrite_with(
    desc: &Desc,
    files: &Files,
    path: &str,
    value: &str,
    seeds: Seeds,
) -> Result<Rewritten, Refusal> {
    let done = splice(files, path, value, seeds)?;
    let mut after = files.to_vec();
    after[done.file].1 = done.text.clone();
    let refusals = scene::check(desc, &after, Seeds::default()).diagnostics;
    if !refusals.is_empty() {
        return Err(Refusal {
            refusals,
            ..refusal(path, Unwritable::Refused)
        });
    }
    Ok(done)
}

/// A tentative in-memory splice. Its caller checks the complete candidate before publication.
pub(crate) fn splice(
    files: &Files,
    path: &str,
    value: &str,
    seeds: Seeds,
) -> Result<Rewritten, Refusal> {
    let new = value.trim();
    if !alone(new) {
        return Err(refusal(path, Unwritable::Value));
    }
    let (file, (span, insert)) = find(files, path, seeds).map_err(|w| refusal(path, w))?;
    let old = &files[file].1;
    let name = path.rsplit('/').next().unwrap_or_default();
    let put = insert.map_or(new.into(), |sep| format!("{sep}{name}: {new}"));
    Ok(Rewritten {
        file,
        text: format!("{}{put}{}", &old[..span.0], &old[span.1..]),
        span,
        was: insert.is_none().then(|| old[span.0..span.1].into()),
    })
}

/// Each block of rows a file writes: its row type and its rows.
fn blocks(text: &str, seeds: Seeds) -> impl Iterator<Item = (Role, Name, Vec<(Name, Value)>)> {
    let mut faults = Vec::new();
    let parts = parse(lex(text, &mut faults, seeds), &mut faults, seeds).0;
    parts.into_iter().filter_map(|p| match p.kind {
        Kind::Table(ty) => Some((Role::Row, ty, p.rows)),
        Kind::Looks(ty) => Some((Role::Look, ty, p.rows)),
        _ => None,
    })
}

/// A tuning path's first step must name only one block role, even in different files.
pub(crate) fn ambiguous_blocks(desc: &Desc, files: &Files) -> Option<String> {
    let mut seen = Vec::new();
    let near = crate::near::Near::new(0, Seeds::default());
    for (_, text) in files {
        for (role, ty, _) in blocks(text, Seeds::default()) {
            let Ok((_, qualified)) = desc.tool(role, &ty.text, &near) else {
                continue;
            };
            if let Some((_, _, prior)) = seen
                .iter()
                .find(|(name, kind, _)| name == &ty.text && *kind != role)
            {
                return Some(format!(
                    "`{}` names both a table and a look block: write `{prior}` and `{qualified}` as their block types so each tuning path names one value",
                    ty.text
                ));
            }
            seen.push((ty.text, role, qualified));
        }
    }
    None
}

/// The file whose block of the path's row type writes the path's value, and
/// where in it the value goes.
fn find(files: &Files, path: &str, seeds: Seeds) -> Result<(usize, Place), Unwritable> {
    let canonical = canonical_path(path).map_err(|_| Unwritable::Path)?;
    let steps: Vec<&str> = canonical.split('/').collect();
    if steps.len() < 2 || steps.iter().any(|s| s.is_empty()) {
        return Err(Unwritable::Path);
    }
    for (i, (_, text)) in files.iter().enumerate() {
        if let Some((_, _, rows)) = blocks(text, seeds).find(|(_, ty, _)| ty.text == steps[0]) {
            let row = rows
                .iter()
                .find(|(k, _)| k.text == steps[1])
                .ok_or(Unwritable::Missing)?;
            return Ok((i, locate(&row.1, &steps[2..], seeds)?));
        }
    }
    Err(Unwritable::Missing)
}

/// Parsed rows for projections that must use the checker's values.
pub(crate) fn trees(files: &Files) -> Vec<(usize, Role, String, String, Value)> {
    files
        .iter()
        .enumerate()
        .flat_map(|(i, (_, text))| {
            blocks(text, Seeds::default()).flat_map(move |(role, ty, rows)| {
                rows.into_iter()
                    .map(move |(key, value)| (i, role, ty.text.clone(), key.text, value))
            })
        })
        .collect()
}

/// Where the value `steps` names under `v` goes.
fn locate(mut v: &Value, steps: &[&str], seeds: Seeds) -> Result<Place, Unwritable> {
    #[cfg(debug_assertions)]
    if let Some(found) = steps
        .last()
        .filter(|_| seeds.has(Seed::FieldAnywhere))
        .and_then(|s| anywhere(v, s))
    {
        return Ok((found.span, None));
    }
    for (n, step) in steps.iter().enumerate() {
        v = match (&v.v, step.parse::<usize>()) {
            (V::Record(fields), Err(_)) => match fields.iter().find(|(f, _)| f.text == *step) {
                Some((_, inner)) => inner,
                None if n + 1 < steps.len() => return Err(Unwritable::LeftOut),
                None => return Ok(insert(v, fields, seeds)),
            },
            (V::List(items), Ok(i)) => items.get(i).ok_or(Unwritable::Grows)?,
            (V::Tuple(items), Ok(i)) => items.get(i).ok_or(Unwritable::Step)?,
            (V::Call(..), _) => return Err(Unwritable::Variant),
            _ => return Err(Unwritable::Step),
        };
    }
    Ok((v.span, None))
}

/// A field inserted after a written record's last field, with its separator;
/// into an empty record, after its brace.
fn insert(record: &Value, fields: &[(Name, Value)], seeds: Seeds) -> Place {
    let (at, sep) = fields
        .last()
        .map_or((record.span.0 + 1, ""), |(_, l)| (l.span.1, ", "));
    (
        (at, at),
        Some([sep, ""][seeds.has(Seed::InsertBare) as usize]),
    )
}

/// Under the seed, the first field named `name` anywhere under `v`.
#[cfg(debug_assertions)]
fn anywhere<'v>(v: &'v Value, name: &str) -> Option<&'v Value> {
    let V::Record(fields) = &v.v else { return None };
    fields.iter().find_map(|(f, inner)| {
        (f.text == name)
            .then_some(inner)
            .or_else(|| anywhere(inner, name))
    })
}

#[cfg(test)]
#[path = "edit_tests.rs"]
mod tests;
