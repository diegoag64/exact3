//! The typed edit (LLP 1172.020 E3, LLP 1172.025 A2a): the value the app's source writes for
//! a numeric property (a length such as `gap` in pixels, or a number such as `opacity`) on
//! the element whose `testId` it writes as a literal, set to a finite number. It is checked here before any host is asked: the value's type, the target,
//! and the whole app compiled with the edited source in memory. Nothing here writes a file.
use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};

/// Why an edit is refused, each as its own finding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The value is not of the property's type, or the property takes no number.
    Type(String),
    /// No element writes the test id, or it does not author the property as a number.
    Target(String),
    /// The edited app would not compile.
    Compile(String),
}

impl Refusal {
    pub fn message(&self) -> &str {
        let (Refusal::Type(m) | Refusal::Target(m) | Refusal::Compile(m)) = self;
        m
    }
}

/// A checked edit of one source file: its text before and after, and the changed lines.
#[derive(Clone, Debug)]
pub struct Edit {
    pub path: PathBuf,
    pub before: String,
    pub after: String,
    pub diff: Vec<String>,
}

/// The value as Contract writes a number, if the property takes one and it is finite.
fn typed(property: &str, value: &str) -> Result<String, Refusal> {
    use contract_lower::tags::AttrTarget;
    let rows = match contract_lower::style_names::lookup(property) {
        Some(AttrTarget::Styles(rows)) => rows,
        _ => {
            let no = format!("`{property}` is no style property an element authors");
            return Err(Refusal::Type(format!("{no}; set one such as `gap`")));
        }
    };
    let numeric = |r: &_| ["dimension", "f32"].contains(&&*contract_lower::vocab::codec(*r));
    if !rows.iter().all(numeric) {
        let kind = format!("`{property}` takes no number");
        let fix = "set its value in the source, or a token it reads with `set-token`";
        return Err(Refusal::Type(format!("{kind}; {fix}")));
    }
    match value.trim().parse::<f64>() {
        Ok(n) if n.is_finite() && value.trim() == value => {
            let unsigned = value.strip_prefix('-').unwrap_or(value);
            let literal = contract_syntax::Lexer::tokenize(unsigned, 1).is_ok_and(|tokens| {
                tokens.first().is_some_and(|token| {
                    matches!(token.kind, contract_syntax::TokenKind::Number(_))
                        && token.span.col == 1
                        && token.span.end_col as usize == unsigned.len() + 1
                })
            });
            Ok(if literal {
                value.to_owned()
            } else {
                format!("{n}")
            })
        }
        _ => Err(Refusal::Type(format!(
            "`{property}` takes a number, such as 16 for 16 pixels, not `{value}`"
        ))),
    }
}

/// `text` with the edit applied, and its changed lines as `-old`, `+new`.
pub fn apply(
    text: &str,
    test_id: &str,
    property: &str,
    value: &str,
) -> Result<(String, Vec<String>), Refusal> {
    apply_with_span(text, test_id, property, value).map(|(after, diff, _)| (after, diff))
}

/// Apply the edit and return the span of the authored literal in `text`.
pub fn apply_with_span(
    text: &str,
    test_id: &str,
    property: &str,
    value: &str,
) -> Result<(String, Vec<String>, contract_syntax::Span), Refusal> {
    use contract_syntax::{Expr, Node};
    let number = typed(property, value)?;
    let file = contract_syntax::parse(text)
        .map_err(|e| Refusal::Compile(format!("the source does not parse: {}", e.message)))?;
    let views = file.components.iter().chain(&file.members);
    let tested = |attrs: &[contract_syntax::Attr]| {
        let id = attrs.iter().find(|a| a.name == "testId");
        matches!(id.map(|a| &a.value), Some(Expr::Str(s, _)) if s == test_id)
    };
    let mut matches = views
        .flat_map(|c| Node::walk(&c.view))
        .filter_map(|n| match n {
            Node::Element { attrs, .. } if tested(attrs) => Some(attrs),
            _ => None,
        });
    let attrs = matches.next().ok_or_else(|| {
        let none = format!("no element of the app's source writes testId \"{test_id}\"");
        Refusal::Target(format!("{none}; name a test id written as a literal"))
    })?;
    if matches.next().is_some() {
        return Err(Refusal::Target(format!(
            "testId {test_id:?} is ambiguous. Use a literal written by one element."
        )));
    }
    let authored = attrs.iter().find(|a| a.name == property && a.written);
    let Some(Expr::Number(_, at)) = authored.map(|a| &a.value) else {
        let what = format!("`{test_id}` does not author `{property}` as a number");
        let fix = "set a property it authors; adding or removing one is another edit";
        return Err(Refusal::Target(format!("{what}; {fix}")));
    };
    let mut lines: Vec<&str> = text.split('\n').collect();
    let line = lines[at.line as usize - 1];
    let (from, to) = (at.col as usize - 1, at.end_col as usize - 1);
    let edited = format!("{}{number}{}", &line[..from], &line[to..]);
    let diff = vec![format!("-{line}"), format!("+{edited}")];
    lines[at.line as usize - 1] = &edited;
    Ok((lines.join("\n"), diff, *at))
}

/// The edit of the app at `app` (its directory), checked: typed, targeted, and compiled.
pub fn check(app: &Path, test_id: &str, property: &str, value: &str) -> Result<Edit, Refusal> {
    let edit = locate(app, test_id, property, value, false)?;
    compile(&edit, false, |path| contract::compile_path(path)).map_err(compile_refusal)?;
    Ok(edit)
}

pub(crate) fn locate(
    app: &Path,
    test_id: &str,
    property: &str,
    value: &str,
    in_place: bool,
) -> Result<Edit, Refusal> {
    use exact_session_host::edit_timing;
    let timing = in_place.then(edit_timing::start).flatten();
    let path = app.join("app.contract");
    let unread = |e: std::io::Error| Refusal::Compile(format!("{}: {e}", path.display()));
    let before = std::fs::read_to_string(&path).map_err(unread)?;
    let (after, diff) = apply(&before, test_id, property, value)?;
    if timing.is_some() {
        edit_timing::finish(
            timing,
            "locate source literal",
            serde_json::json!({"source_bytes":after.len()}),
        );
    }
    Ok(Edit {
        path,
        before,
        after,
        diff,
    })
}

fn compile<T>(
    edit: &Edit,
    mapped: bool,
    compiler: impl FnOnce(&Path) -> Result<T, contract::CompileError>,
) -> Result<T, contract::CompileError> {
    let timing = exact_session_host::edit_timing::start();
    let texts = vec![(edit.path.clone(), edit.after.clone())];
    let compiled = contract::with_contract_texts(texts, || compiler(&edit.path));
    if timing.is_some() {
        exact_session_host::edit_timing::finish(
            timing,
            if mapped {
                "compile source"
            } else {
                "compile edit preflight"
            },
            serde_json::json!({"accepted":compiled.is_ok(),"source_bytes":edit.after.len()}),
        );
    }
    compiled
}

pub(crate) fn mapped(
    edit: &Edit,
) -> Result<(exact_plan::Plan, contract::SourceMap), contract::CompileError> {
    compile(edit, true, |path| {
        contract::compile_path_mapped_with_omissions(path, true)
    })
}

pub(crate) fn compile_refusal(error: contract::CompileError) -> Refusal {
    let why = format!("the edited app does not compile: {}", error.message);
    Refusal::Compile(format!("{why}; give a value the property takes"))
}

/// Publish the checked bytes atomically. One writer can stage beside a source at a time.
pub(crate) fn commit(edit: &Edit) -> Result<(), String> {
    stage(edit)?.commit()
}

pub(crate) struct Staged<'a> {
    edit: &'a Edit,
    temporary: PathBuf,
    committed: bool,
}

impl Staged<'_> {
    pub fn commit(mut self) -> Result<(), String> {
        let result = (|| {
            self.check_preimage()?;
            fs::rename(&self.temporary, &self.edit.path)
        })();
        self.committed = result.is_ok();
        result.map_err(|error| file_error(&self.edit.path, error))
    }

    fn check_preimage(&self) -> io::Result<()> {
        if fs::read(&self.edit.path)? != self.edit.before.as_bytes() {
            return Err(io::Error::other(
                "the source changed since this edit was checked",
            ));
        }
        Ok(())
    }
}

impl Drop for Staged<'_> {
    fn drop(&mut self) {
        if !self.committed {
            let _ = fs::remove_file(&self.temporary);
        }
    }
}

pub(crate) fn stage(edit: &Edit) -> Result<Staged<'_>, String> {
    let path = &edit.path;
    let failed = |error| file_error(path, error);
    let metadata = fs::symlink_metadata(path).map_err(failed)?;
    if !metadata.is_file() {
        return Err(failed(io::Error::other(
            "the source must be a regular file",
        )));
    }
    OpenOptions::new().write(true).open(path).map_err(failed)?;
    let temporary = path.with_extension("contract.edit");
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .map_err(failed)?;
    let staged = Staged {
        edit,
        temporary,
        committed: false,
    };
    file.set_permissions(metadata.permissions())
        .map_err(failed)?;
    file.write_all(edit.after.as_bytes()).map_err(failed)?;
    file.sync_all().map_err(failed)?;
    staged.check_preimage().map_err(failed)?;
    Ok(staged)
}

fn file_error(path: &Path, error: io::Error) -> String {
    format!(
        "{}: {error}. Restore write access or read the current source and retry.",
        path.display()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeded_duplicate_literal_test_id_is_ambiguous() {
        let text = "component App\n  view\n    column\n      text \"First\" testId=\"target\" opacity=1\n      text \"Second\" testId=\"target\" opacity=1\n";
        let result = apply(text, "target", "opacity", "0.5");
        assert!(
            matches!(&result, Err(Refusal::Target(message)) if message.contains("ambiguous")),
            "{result:?}"
        );
    }
    #[test]
    fn seeded_two_literal_inverses_restore_each_saved_preimage() {
        let original = "component App\r\n  view\r\n    column testId=\"target\" gap=8.0\r\n      text \"A\"\r\n      text \"B\"\r\n";
        let set = |text: &str, value: &str| apply(text, "target", "gap", value).unwrap().0;
        let first = set(original, "16.00");
        let second = set(&first, "24");
        let undo_second = set(&second, "16.00");
        let undo_first = set(&undo_second, "8.0");
        assert_eq!(undo_second, first);
        assert_eq!(undo_first, original);
        assert!(first.contains("gap=16.00\r\n"));
        assert!(set(original, "+.5").contains("gap=0.5\r\n"));
    }
}
