//! Apple build admission for a compiled collection envelope.

use super::{Failure, Result};
use contract::{CompileError, CompiledCollection, PortCompiled, SourceMap};
use exact_diag::{Applicability, Diagnostic, Fix, Range};
use exact_plan::{
    collection::{ORIGIN, SERVED},
    Plan,
};
use std::path::Path;

pub(super) enum Target<'a> {
    Standalone(&'a Path, bool),
    Resident,
    Core,
}

pub(super) struct Origin {
    pub(super) envelope: Vec<u8>,
    pub(super) declaration: String,
    range: Option<Range>,
}

pub(super) fn compile(
    source: &Path,
    target: Target<'_>,
    compiler_error: impl FnOnce(CompileError) -> Failure,
) -> Result<(Plan, SourceMap)> {
    compile_for_build(source, target, false, compiler_error).map(|(compiled, _)| compiled)
}

pub(super) fn compile_for_build(
    source: &Path,
    target: Target<'_>,
    qualify: bool,
    compiler_error: impl FnOnce(CompileError) -> Failure,
) -> Result<((Plan, SourceMap), Option<Origin>)> {
    match contract::compile_path_ported(source).map_err(compiler_error)? {
        PortCompiled::Ordinary(plan, map) => Ok(((plan, map), None)),
        PortCompiled::Collection(compiled) => {
            let (plan, origin) = Origin::select(source, target, compiled, declaration_range)?;
            if qualify {
                Ok((plan, Some(origin)))
            } else {
                Err(origin.window_refusal(source))
            }
        }
    }
}

impl Origin {
    pub(super) fn select(
        source: &Path,
        target: Target<'_>,
        compiled: CompiledCollection,
        locate: impl FnOnce(&Path, &SourceMap) -> Option<Range>,
    ) -> Result<((Plan, SourceMap), Self)> {
        let declaration = compiled.plan.declaration();
        let name = &declaration.name;
        let range = locate(source, &compiled.map);
        match declaration.authority {
            SERVED => {
                return Err(refusal(
                    source,
                    range,
                    format!("Apple builds do not yet carry the served collection `{name}`."),
                ));
            }
            ORIGIN => {}
            other => {
                return Err(format!("unexpected authority {other} for collection `{name}`").into())
            }
        }
        let message = match target {
            Target::Resident => {
                format!("Apple's resident host does not yet carry the collection `{name}`.")
            }
            Target::Core => {
                format!("The Apple incremental-core product does not yet carry the collection `{name}`.")
            }
            Target::Standalone(app_dir, compile_only) => {
                let plan = compiled.plan.plan();
                if crate::selection::app_canvas(plan, app_dir, compile_only)?.is_empty() {
                    return Ok((
                        (plan.clone(), compiled.map),
                        Self {
                            envelope: compiled.envelope,
                            declaration: name.clone(),
                            range,
                        },
                    ));
                }
                format!("Apple Canvas products do not yet carry the collection `{name}`.")
            }
        };
        Err(refusal(source, range, message))
    }

    pub(super) fn window_refusal(self, source: &Path) -> Failure {
        refusal(
            source,
            self.range,
            format!(
                "Apple admits the origin collection `{}`. The store links. This build cannot yet open the window that shows it.",
                self.declaration
            ),
        )
    }
}

/// The envelope names the declaration but carries no source coordinates. Reuse the
/// compiler's unported diagnostic over the same source texts for its declaration range.
pub(super) fn declaration_range(source: &Path, map: &SourceMap) -> Option<Range> {
    let texts = map
        .compiled_sources()
        .map(|(path, text)| (path.to_owned(), text.to_owned()))
        .collect();
    let diagnostic = contract::with_contract_texts(texts, || contract::compile_path_mapped(source))
        .err()
        .filter(|error| error.id == "lower-collection-port")?;
    let file = diagnostic.file?;
    let text = map
        .compiled_sources()
        .find_map(|(path, text)| (path == &*file).then_some(text))?;
    let span = diagnostic.span;
    let line = text
        .split_inclusive('\n')
        .take(span.line.checked_sub(1)? as usize)
        .map(str::len)
        .sum::<usize>();
    let start = line + span.col.checked_sub(1)? as usize;
    let end = line + span.end_col.checked_sub(1)? as usize;
    if end < start || !text.is_char_boundary(start) || !text.is_char_boundary(end) {
        return None;
    }
    // Apple plan admission reports the compiler's UTF-8 byte column.
    Some(Range {
        file: file.display().to_string(),
        start,
        end,
        line: span.line as usize,
        column: span.col as usize,
    })
}

fn refusal(source: &Path, range: Option<Range>, message: String) -> Failure {
    let message = if range.is_some() {
        message
    } else {
        format!("{}: {message}", source.display())
    };
    let diagnostic = Diagnostic::new(crate::failure::CHECK_FAILED, message)
        .lost("No Apple app was built.")
        .fix(Fix::command(
            "Use an Apple toolchain that carries this collection on the selected product",
            Applicability::None,
            std::env::args(),
        ));
    Failure::Findings(vec![match range {
        Some(range) => diagnostic.range(range),
        None => diagnostic,
    }])
}
