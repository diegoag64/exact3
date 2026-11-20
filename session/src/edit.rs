//! Checked source edits (LLP 1172.020 E3, LLP 1172.025 A2a).
use contract_syntax::{Attr, Expr, File, Node, Span, VisitSpans};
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
    pub at: Span,
    entry: PathBuf,
    overlays: Vec<(PathBuf, String)>,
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
    use exact_kernel::{
        style::{roles, theme},
        StyleCodec, StyleProps, StyleValue,
    };
    if rows.iter().any(|row| {
        matches!(
            row.codec(),
            StyleCodec::ColorValue
                | StyleCodec::KeywordColor
                | StyleCodec::Paint
                | StyleCodec::BoxShadow
                | StyleCodec::TextShadow
        )
    }) && (roles::role(text).is_some()
        || text
            .split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | ','))
            .any(|word| roles::role(word).is_some()))
    {
        return false;
    }
    let mut style = StyleProps::default();
    let check = |value: &str| {
        let value = StyleValue::Text(value.into());
        rows.iter()
            .all(|&row| value.unsets(row) || style.set_dynamic(row, &value).is_ok())
    };
    let (valid, references) = theme::recorded(|| {
        let mut check = check;
        check(text)
            || (rows.len() > 1
                && exact_kernel::style::sides::values(text)
                    .into_iter()
                    .all(check))
    });
    valid && references.is_empty()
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
    let file = parse(text)?;
    let mut targets = Targets::default();
    targets.read(Path::new("app.contract"), &file, test_id);
    let (_, head) = targets.only(test_id)?;
    apply_to(text, file, head, test_id, property, value)
}

fn parse(text: &str) -> Result<File, Refusal> {
    contract_syntax::parse(text)
        .map_err(|e| Refusal::Compile(format!("the source does not parse: {}", e.message)))
}

fn nodes(file: &File) -> impl Iterator<Item = &Node> {
    file.components
        .iter()
        .chain(&file.members)
        .flat_map(|component| Node::walk(&component.view))
}

#[derive(Default)]
struct Targets {
    literal: Vec<(PathBuf, Span)>,
    computed: Vec<(PathBuf, Span)>,
}

impl Targets {
    fn read(&mut self, path: &Path, file: &File, id: &str) {
        for node in nodes(file) {
            let Node::Element { attrs, span, .. } = node else {
                continue;
            };
            let Some(attr) = attrs.iter().find(|a| a.name == "testId" && a.written) else {
                continue;
            };
            match &attr.value {
                Expr::Str(value, _) if value == id => self.literal.push((path.into(), *span)),
                Expr::Str(..) => {}
                value if may_name(value, id) => self.computed.push((path.into(), attr.span)),
                _ => {}
            }
        }
    }

    fn only(self, id: &str) -> Result<(PathBuf, Span), Refusal> {
        let locations = |sites: &[(PathBuf, Span)]| {
            sites
                .iter()
                .map(|(path, span)| format!("{}:{span}", path.display()))
                .collect::<Vec<_>>()
                .join(", ")
        };
        match (self.literal.len(), self.computed.is_empty()) {
            (1, true) => Ok(self.literal.into_iter().next().unwrap()),
            (2.., _) => Err(Refusal::Target(format!(
                "testId {id:?} is ambiguous at {}. Use a literal written by one element.",
                locations(&self.literal)
            ))),
            (_, false) => Err(Refusal::Target(format!(
                "testId {id:?} cannot be resolved: the testId at {} is not literal. Use a literal written by one element.",
                locations(&self.computed)
            ))),
            (0, true) => Err(Refusal::Target(format!(
                "no element of the app's source writes testId {id:?}; name a test id written as a literal"
            ))),
        }
    }
}

fn may_name(value: &Expr, id: &str) -> bool {
    use contract_syntax::TemplatePart::Text;
    match value {
        Expr::Str(value, _) => value == id,
        Expr::Template(parts, _) => {
            !matches!(parts.first(), Some(Text(prefix)) if !id.starts_with(prefix))
                && !matches!(parts.last(), Some(Text(suffix)) if !id.ends_with(suffix))
        }
        Expr::Ternary(_, yes, no, _) => may_name(yes, id) || may_name(no, id),
        _ => true,
    }
}

fn apply_to(
    text: &str,
    mut file: File,
    head: Span,
    test_id: &str,
    property: &str,
    value: &str,
) -> Result<(String, Vec<String>, Span), Refusal> {
    use contract_lower::tags::AttrTarget;
    let Some(AttrTarget::Styles(rows)) = contract_lower::style_names::lookup(property) else {
        return Err(Refusal::Type(format!(
            "`{property}` is no style property an element authors; set one such as `gap`"
        )));
    };
    let _theme = file.theme.as_ref().map(|theme| {
        exact_kernel::style::theme::declarations(theme.entries.iter().filter_map(|attr| {
            let Expr::Str(value, _) = &attr.value else {
                return None;
            };
            Some((attr.name.as_str(), value.as_str(), false))
        }))
    });
    let literal = literal(property, rows, value)?;
    let Some(Node::Element { attrs, .. }) = nodes(&file).find(|node| node.span() == head) else {
        return Err(Refusal::Target(format!(
            "testId {test_id:?} has no element at {head}"
        )));
    };
    let mut lines: Vec<&str> = text.split('\n').collect();
    let (at, replacement) = if let Some(attr) =
        attrs.iter().find(|a| a.name == property && a.written)
    {
        if !authored_literal(&attr.value, rows) {
            let end = file
                .names
                .extents
                .get(&attr.span)
                .unwrap_or(&attr.value.span())
                .to_owned();
            let first = attr.span.line as usize - 1;
            let last = end.line as usize - 1;
            let mut written = lines[first..=last].to_vec();
            written[0] = &written[0][attr.span.end_col as usize - 1..];
            let tail = written[last - first];
            written[last - first] =
                &tail[..tail.len() - (lines[last].len() - (end.end_col as usize - 1))];
            let binding = written.join("\n");
            let binding = binding.trim_start().trim_start_matches('=').trim();
            return Err(Refusal::Target(format!(
                "`{test_id}` binds `{property}` to {binding}. Edit its source expression or use set-token on its declaration."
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
        (at, literal.clone())
    } else {
        let last = attrs
            .iter()
            .filter(|a| a.written && a.span != head && !a.name.starts_with(':'))
            .map(|a| file.names.extents.get(&a.span).unwrap_or(&a.span))
            .map(|end| end.line)
            .max()
            .unwrap_or(head.line);
        let at = header_end(text, head, last).ok_or_else(|| {
            Refusal::Target(format!(
                "Cannot append `{property}` to `{test_id}`'s header. Add it in Contract."
            ))
        })?;
        (at, format!(" {property}={literal}"))
    };
    let line = lines[at.line as usize - 1];
    let (from, to) = (at.col as usize - 1, at.end_col as usize - 1);
    let edited = format!("{}{replacement}{}", &line[..from], &line[to..]);
    let diff = vec![format!("-{line}"), format!("+{edited}")];
    lines[at.line as usize - 1] = &edited;
    let after = lines.join("\n");
    if !same_except_property(&mut file, &after, head, property, &literal) {
        return Err(Refusal::Target(format!(
            "Cannot prove this edit changes only `{property}` on testId {test_id:?}. Edit its declaration in Contract."
        )));
    }
    Ok((after, diff, at))
}

fn header_end(text: &str, head: Span, last_line: u32) -> Option<contract_syntax::Span> {
    use contract_syntax::{Lexer, Span, TokenKind};
    let tokens = Lexer::tokenize(text, 1).ok()?;
    let mut end = head;
    for token in tokens.iter().skip_while(|token| token.span < head) {
        match token.kind {
            TokenKind::Newline if end.line >= last_line => {
                return Some(Span::point(end.line, end.end_col));
            }
            TokenKind::Newline | TokenKind::Indent | TokenKind::Dedent | TokenKind::Eof => {}
            _ => end = token.span,
        }
    }
    None
}

fn element_attrs(nodes: &mut [Node], head: Span) -> Option<&mut Vec<Attr>> {
    for node in nodes {
        if node.span() == head {
            return match node {
                Node::Element { attrs, .. } => Some(attrs),
                _ => None,
            };
        }
        for (children, _) in node.scoped_child_lists_mut() {
            if let Some(attrs) = element_attrs(children, head) {
                return Some(attrs);
            }
        }
    }
    None
}

/// Compare the parsed files after removing the intended property from the intended element.
fn same_except_property(
    before: &mut File,
    text: &str,
    head: Span,
    property: &str,
    literal: &str,
) -> bool {
    fn remove(file: &mut File, head: Span, property: &str) -> Option<Span> {
        let attrs = file
            .components
            .iter_mut()
            .chain(&mut file.members)
            .find_map(|component| element_attrs(&mut component.view, head))?;
        let index = attrs
            .iter()
            .position(|attr| attr.written && attr.name == property)?;
        Some(attrs.remove(index).value.span())
    }

    let Ok(mut after) = contract_syntax::parse(text) else {
        return false;
    };
    let Some(span) = remove(&mut after, head, property) else {
        return false;
    };
    let value = text
        .split('\n')
        .nth(span.line as usize - 1)
        .and_then(|line| line.get(span.col as usize - 1..span.end_col as usize - 1));
    if value != Some(literal) {
        return false;
    }
    remove(before, head, property);
    for file in [&mut *before, &mut after] {
        file.names = Default::default();
        file.visit_spans(&mut |span| *span = Span::default());
    }
    *before == after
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
    let timing = in_place
        .then(exact_session_host::edit_timing::start)
        .flatten();
    let edit = locate_in(app, test_id, property, value, &[])?;
    if timing.is_some() {
        exact_session_host::edit_timing::finish(
            timing,
            "locate source literal",
            serde_json::json!({"source_bytes":edit.after.len()}),
        );
    }
    Ok(edit)
}

/// Resolve one authored element in the same graph the compiler loads.
pub fn locate_in(
    app: &Path,
    test_id: &str,
    property: &str,
    value: &str,
    overlays: &[(PathBuf, String)],
) -> Result<Edit, Refusal> {
    let app = app
        .canonicalize()
        .map_err(|e| Refusal::Compile(format!("{}: {e}", app.display())))?;
    let entry = app.join("app.contract");
    let overlays = overlays
        .iter()
        .map(|(path, text)| {
            (
                path.canonicalize().unwrap_or_else(|_| path.clone()),
                text.clone(),
            )
        })
        .collect::<Vec<_>>();
    let graph = contract::with_contract_texts(overlays.to_vec(), || contract::source_graph(&entry));
    if let Some(error) = graph.errors.first() {
        return Err(Refusal::Compile(format!(
            "the source graph does not resolve: {error}"
        )));
    }
    let mut files = std::collections::BTreeMap::new();
    let mut targets = Targets::default();
    for source in graph.sources {
        let path = source.path;
        if path.extension().is_none_or(|ext| ext != "contract") || files.contains_key(&path) {
            continue;
        }
        let before = match overlays.iter().find(|(file, _)| *file == path) {
            Some((_, text)) => text.clone(),
            None => fs::read_to_string(&path)
                .map_err(|e| Refusal::Compile(format!("{}: {e}", path.display())))?,
        };
        let display = path.strip_prefix(&app).unwrap_or(&path);
        let file = parse(&before)
            .map_err(|e| Refusal::Compile(format!("{}: {}", display.display(), e.message())))?;
        targets.read(display, &file, test_id);
        files.insert(path, (before, file));
    }
    let (path, head) = targets.only(test_id)?;
    let path = app.join(path);
    if !path.starts_with(&app) {
        return Err(Refusal::Target(format!(
            "testId {test_id:?} is declared outside this app at {}:{head}. Edit it in its owning app.",
            path.display()
        )));
    }
    let (before, file) = files.remove(&path).expect("located source is in the graph");
    let (after, diff, at) = apply_to(&before, file, head, test_id, property, value)?;
    Ok(Edit {
        path,
        before,
        after,
        diff,
        at,
        entry,
        overlays,
    })
}

impl Edit {
    /// Require the entry file on hosts whose replay stores a single source preimage.
    pub fn entry_only(&self) -> Result<(), Refusal> {
        if self.path == self.entry {
            Ok(())
        } else {
            Err(Refusal::Target(format!(
                "The declaration is in {}. This host can replay edits to app.contract; edit the named file in Contract and reopen.",
                self.path.strip_prefix(self.entry.parent().unwrap()).unwrap_or(&self.path).display()
            )))
        }
    }
}

fn compile<T>(
    edit: &Edit,
    mapped: bool,
    compiler: impl FnOnce(&Path) -> Result<T, contract::CompileError>,
) -> Result<T, contract::CompileError> {
    let timing = exact_session_host::edit_timing::start();
    let mut texts = edit.overlays.clone();
    texts.retain(|(path, _)| *path != edit.path);
    texts.push((edit.path.clone(), edit.after.clone()));
    let compiled = contract::with_contract_texts(texts, || compiler(&edit.entry));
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

/// Compile the candidate at the app's original entry, with the selected file overlaid.
pub fn mapped(edit: &Edit) -> Result<exact_session_host::CompiledStyle, contract::CompileError> {
    compile(edit, true, |path| {
        contract::compile_path_mapped_with_omissions(path, true)
    })
    .map(|plan| exact_session_host::CompiledStyle {
        path: edit.path.clone(),
        plan,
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
