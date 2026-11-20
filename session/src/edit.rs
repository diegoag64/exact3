//! Checked source edits (LLP 1172.020 E3, LLP 1172.025 A2a).
use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};

/// Why an edit is refused, each as its own finding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The property or value is outside the typed writer’s vocabulary.
    Type(String),
    /// The target is missing, ambiguous or uses an expression.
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

fn literal(property: &str, rows: &[exact_kernel::StyleId], value: &str) -> Result<String, Refusal> {
    use exact_kernel::StyleCodec::*;
    let numeric = rows
        .iter()
        .all(|row| matches!(row.codec(), Dimension | F32));
    let text = rows.iter().all(|row| {
        matches!(
            row.codec(),
            Dimension | F32 | ColorValue | KeywordColor | Paint | BoxShadow | TextShadow
        ) && exact_kernel::style::takes_text(*row)
    });
    if numeric {
        if let Ok(n) = value.parse::<f64>() {
            if n.is_finite() {
                let unsigned = value.strip_prefix('-').unwrap_or(value);
                let spelled = contract_syntax::Lexer::tokenize(unsigned, 1).is_ok_and(|tokens| {
                    tokens.first().is_some_and(|token| {
                        matches!(token.kind, contract_syntax::TokenKind::Number(_))
                            && token.span.col == 1
                            && token.span.end_col as usize == unsigned.len() + 1
                    })
                });
                return Ok(if spelled {
                    value.to_owned()
                } else {
                    n.to_string()
                });
            }
        }
    }
    if text && !value.trim().is_empty() && !value.contains(['\n', '\r']) {
        if !style_text(value, rows) {
            return Err(Refusal::Type(format!(
                "`{property}` expects a literal of its schema type ({}). Give a CSS value of that type, or use set-token on its declaration.",
                contract_lower::vocab::codec(rows[0])
            )));
        }
        return Ok(serde_json::Value::String(value.to_owned()).to_string());
    }
    let fix = if numeric {
        "give a finite number, such as 16"
    } else {
        "edit the property in Contract or change its token with set-token"
    };
    Err(Refusal::Type(format!(
        "`{property}` cannot take `{value}` through this writer. {fix}."
    )))
}

pub(crate) fn valid_offer(property: &str, value: &str) -> bool {
    use contract_lower::tags::AttrTarget;
    match contract_lower::style_names::lookup(property) {
        Some(AttrTarget::Styles(rows)) => literal(property, rows, value).is_ok(),
        _ => false,
    }
}

fn authored_literal(value: &contract_syntax::Expr, rows: &[exact_kernel::StyleId]) -> bool {
    use contract_syntax::Expr;
    match value {
        Expr::Number(..) => true,
        Expr::Str(text, _) => style_text(text, rows),
        _ => false,
    }
}

fn style_text(text: &str, rows: &[exact_kernel::StyleId]) -> bool {
    use exact_kernel::{StyleProps, StyleValue};
    let mut style = StyleProps::default();
    let mut check = |value: &str| {
        let value = StyleValue::Text(value.into());
        rows.iter()
            .all(|&row| value.unsets(row) || style.set_dynamic(row, &value).is_ok())
    };
    check(text)
        || (rows.len() > 1
            && exact_kernel::style::sides::values(text)
                .into_iter()
                .all(check))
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

/// Prepare the edit and return the literal range or insertion point.
pub fn apply_with_span(
    text: &str,
    test_id: &str,
    property: &str,
    value: &str,
) -> Result<(String, Vec<String>, contract_syntax::Span), Refusal> {
    use contract_lower::tags::AttrTarget;
    use contract_syntax::{Expr, Lexer, Node, Span, TokenKind};

    let Some(AttrTarget::Styles(rows)) = contract_lower::style_names::lookup(property) else {
        return Err(Refusal::Type(format!(
            "`{property}` is no style property an element authors; set one such as `gap`"
        )));
    };
    let literal = literal(property, rows, value)?;
    let file = contract_syntax::parse(text)
        .map_err(|e| Refusal::Compile(format!("the source does not parse: {}", e.message)))?;
    let mut matches = file
        .components
        .iter()
        .chain(&file.members)
        .flat_map(|component| Node::walk(&component.view))
        .filter_map(|node| match node {
            Node::Element { attrs, span, .. }
                if attrs.iter().any(|a| {
                    a.name == "testId"
                        && a.written
                        && matches!(&a.value, Expr::Str(id, _) if id == test_id)
                }) =>
            {
                Some((attrs, *span))
            }
            _ => None,
        });
    let (attrs, head) = matches.next().ok_or_else(|| {
        let none = format!("no element of the app's source writes testId \"{test_id}\"");
        Refusal::Target(format!("{none}; name a test id written as a literal"))
    })?;
    if matches.next().is_some() {
        return Err(Refusal::Target(format!(
            "testId {test_id:?} is ambiguous. Use a literal written by one element."
        )));
    }
    let mut lines: Vec<&str> = text.split('\n').collect();
    let (at, replacement) = if let Some(attr) =
        attrs.iter().find(|a| a.name == property && a.written)
    {
        if !authored_literal(&attr.value, rows) {
            return Err(Refusal::Target(format!(
                "`{test_id}` binds `{property}` to an expression. Edit its source or use set-token on its declaration."
            )));
        }
        let at = attr.value.span();
        if file
            .names
            .extents
            .get(&attr.span)
            .is_some_and(|end| end.line != at.line)
        {
            return Err(Refusal::Target(format!(
                "`{test_id}` writes `{property}` across lines. Edit its literal in Contract."
            )));
        }
        (at, literal)
    } else {
        // Use the last ordinary attribute, before parts or children. The lexer
        // stops the insertion before an inline comment, including on the head.
        let last = attrs
            .iter()
            .rev()
            .find(|a| a.written && !a.name.starts_with(':'));
        let end = last.map_or(head, |a| {
            file.names.extents.get(&a.span).copied().unwrap_or(a.span)
        });
        let line = lines[end.line as usize - 1];
        let trimmed = line.trim_start();
        let at = Lexer::tokenize(trimmed, end.line)
            .ok()
            .and_then(|tokens| {
                tokens
                    .iter()
                    .rev()
                    .find(|t| {
                        !matches!(
                            t.kind,
                            TokenKind::Newline
                                | TokenKind::Eof
                                | TokenKind::Indent
                                | TokenKind::Dedent
                        )
                    })
                    .map(|t| t.span.end_col)
            })
            .ok_or_else(|| {
                Refusal::Target(format!(
                "Cannot append `{property}` to `{test_id}`'s continued header. Add it in Contract."
            ))
            })?;
        let col = (line.len() - trimmed.len()) as u32 + at;
        (Span::point(end.line, col), format!(" {property}={literal}"))
    };
    let line = lines[at.line as usize - 1];
    let (from, to) = (at.col as usize - 1, at.end_col as usize - 1);
    let edited = format!("{}{replacement}{}", &line[..from], &line[to..]);
    let diff = vec![format!("-{line}"), format!("+{edited}")];
    lines[at.line as usize - 1] = &edited;
    Ok((lines.join("\n"), diff, at))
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

pub(crate) struct Staged {
    path: PathBuf,
    before: String,
    temporary: PathBuf,
    committed: bool,
}

impl Staged {
    pub fn commit(mut self) -> Result<(), String> {
        let result = (|| {
            self.check_preimage()?;
            fs::rename(&self.temporary, &self.path)
        })();
        self.committed = result.is_ok();
        result.map_err(|error| file_error(&self.path, error))
    }

    fn check_preimage(&self) -> io::Result<()> {
        if fs::read(&self.path)? != self.before.as_bytes() {
            return Err(io::Error::other(
                "the source changed since this edit was checked",
            ));
        }
        Ok(())
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        if !self.committed {
            let _ = fs::remove_file(&self.temporary);
        }
    }
}

pub(crate) fn stage(edit: &Edit) -> Result<Staged, String> {
    stage_text(&edit.path, &edit.before, &edit.after)
}

pub(crate) fn stage_text(path: &Path, before: &str, after: &str) -> Result<Staged, String> {
    let failed = |error| file_error(path, error);
    let metadata = fs::symlink_metadata(path).map_err(failed)?;
    if !metadata.is_file() {
        return Err(failed(io::Error::other(
            "the source must be a regular file",
        )));
    }
    OpenOptions::new().write(true).open(path).map_err(failed)?;
    let temporary = path.with_added_extension("edit");
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .map_err(failed)?;
    let staged = Staged {
        path: path.into(),
        before: before.into(),
        temporary,
        committed: false,
    };
    file.set_permissions(metadata.permissions())
        .map_err(failed)?;
    file.write_all(after.as_bytes()).map_err(failed)?;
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
#[path = "edit_tests.rs"]
mod tests;
