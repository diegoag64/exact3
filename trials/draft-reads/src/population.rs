//! The population: every program the brief names, accepted by the copied
//! compiler, parsed and expanded by the compiler's own syntax crate.
//!
//! A program counts only if `contract::compile_path` (or `contract::compile`
//! for a text) accepts it. Its tree for the analysis is
//! `contract_syntax::parse_source` of each file, the files its relative `use`s
//! and `exact:content` name merged in, then `contract_syntax::expand_all`.
//! A module `use` (`@exact/…`, `@fixture/…`) brings commands and sources,
//! never a component with actions, and is not read.

use crate::analysis::{self, Program};
use contract_syntax::{Component, Expr, File, Span, Stmt};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The repository root.
pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("root")
}

/// The population's sources, each a name and the directories searched.
pub const SOURCES: &[(&str, &[&str])] = &[
    ("semantics corpus", &["semantics/corpus"]),
    ("apps", &["apps"]),
    (
        "web fixtures",
        &[
            "host/web-js/conformance",
            "host/web-js/testdata",
            "host/web/tests/fixtures",
            "web/tests/fixtures",
        ],
    ),
    (
        "compiler tests",
        &[
            "contract/corpus",
            "contract/cli/tests",
            "contract/reference",
            "contract/lib",
        ],
    ),
    (
        "other in-tree programs",
        &[
            "engine/shell/tests/apps",
            "engine/cost",
            "explore-runner",
            "diag/fixtures",
            "runner/tests",
            "painted/tests",
            "semantics/pending",
        ],
    ),
];

/// One program: where it is, and its text when it is not a file.
pub struct Entry {
    pub source: &'static str,
    /// A staged copy's directory and the repository directory it stands for.
    pub alias: Option<(PathBuf, String)>,
    pub name: String,
    pub path: Option<PathBuf>,
    pub text: String,
}

/// One authored action, as the expanded program holds it.
pub struct Act {
    /// `file:line` of the authored `action` line, the population's key.
    pub key: String,
    pub name: String,
    pub component: String,
    pub found: analysis::Found,
    pub statements: usize,
    /// Where the authored action is written: source id, first and last line.
    pub lines: (u32, u32, u32),
    pub work: crate::workarounds::Found,
}

/// Every `.contract` program under `dir`, sidecar tests left out, as the
/// difftest collects its corpus.
pub fn files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if dir.exists() {
        contract_difftest::collect(dir, &mut out).expect("collect");
    }
    out.retain(|p| {
        !p.components()
            .any(|c| c.as_os_str() == "target" || c.as_os_str() == "node_modules")
    });
    out.sort();
    out
}

/// Every entry of every source.
pub fn entries() -> Vec<Entry> {
    let root = root();
    let mut out = Vec::new();
    for (source, dirs) in SOURCES {
        for d in *dirs {
            for p in files(&root.join(d)) {
                let text = std::fs::read_to_string(&p).expect("read");
                let name = p.strip_prefix(&root).unwrap_or(&p).display().to_string();
                let staged = stage(&p);
                let alias = staged.as_ref().map(|(dir, _)| {
                    (
                        dir.clone(),
                        p.parent()
                            .and_then(|d| d.strip_prefix(&root).ok())
                            .unwrap()
                            .display()
                            .to_string(),
                    )
                });
                let path = staged.map_or(p, |(_, at)| at);
                out.push(Entry {
                    source,
                    alias,
                    name,
                    path: Some(path),
                    text,
                });
            }
        }
    }
    for (name, text) in crate::embedded::programs(&root.join("contract")) {
        out.push(Entry {
            source: "compiler tests (Rust-embedded)",
            alias: None,
            name,
            path: None,
            text,
        });
    }
    out
}

/// A module fixture's app (`contract/cli/tests/<module>/app/`), staged as
/// its tests stage it: the app's files, and the module beside them under
/// `node_modules/@fixture/<module>`. The staged directory and file.
fn stage(p: &Path) -> Option<(PathBuf, PathBuf)> {
    let app = p.parent()?;
    let module = app.parent()?;
    if app.file_name()? != "app"
        || module.parent()?.file_name()? != "tests"
        || !module.join("package.json").exists()
    {
        return None;
    }
    let name = module.file_name()?.to_str()?;
    let dir = std::env::temp_dir().join(format!("draft-reads-{name}-{}", std::process::id()));
    copy(
        module,
        &dir.join("node_modules/@fixture").join(name),
        &["app"],
    );
    copy(app, &dir, &[]);
    Some((dir.clone(), dir.join(p.file_name()?)))
}

/// Remove this process's staged copies.
pub fn unstage() {
    let tail = format!("-{}", std::process::id());
    for e in std::fs::read_dir(std::env::temp_dir())
        .into_iter()
        .flatten()
        .flatten()
    {
        let n = e.file_name().to_string_lossy().to_string();
        if n.starts_with("draft-reads-") && n.ends_with(&tail) {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

fn copy(from: &Path, to: &Path, skip: &[&str]) {
    std::fs::create_dir_all(to).expect("stage");
    for e in std::fs::read_dir(from).expect("read").flatten() {
        let name = e.file_name();
        if skip.iter().any(|s| name == *s) {
            continue;
        }
        if e.path().is_dir() {
            copy(&e.path(), &to.join(&name), &[]);
        } else {
            std::fs::copy(e.path(), to.join(&name)).expect("copy");
        }
    }
}

/// Whether the compiler accepts the entry, and its first refusal if not.
pub fn accepted(e: &Entry) -> Result<(), String> {
    let r = match &e.path {
        Some(p) => contract::compile_path(p).map(|_| ()),
        None => contract::compile(&e.text).map(|_| ()),
    };
    r.map_err(|err| err.id.to_string())
}

/// The entry's files merged as the analysis reads them, and each source
/// id's display name.
pub fn load(e: &Entry) -> Result<(File, Vec<String>), String> {
    let mut names = vec![e.name.clone()];
    let mut file = contract_syntax::parse_source(&e.text, 0).map_err(|x| x.message)?;
    let mut seen: BTreeSet<PathBuf> = BTreeSet::new();
    let mut queue: Vec<(File, Option<PathBuf>)> = Vec::new();
    let uses = |f: &File, at: Option<&Path>| -> Vec<PathBuf> {
        f.uses
            .iter()
            .filter_map(|u| {
                if u.path == "exact:content" {
                    Some(root().join("contract/lib/content.contract"))
                } else if u.path.starts_with("./") || u.path.starts_with("../") {
                    at.and_then(|p| p.parent()).map(|d| d.join(&u.path))
                } else {
                    None
                }
            })
            .collect()
    };
    let mut todo = uses(&file, e.path.as_deref());
    while let Some(p) = todo.pop() {
        let p = p
            .canonicalize()
            .map_err(|x| format!("{}: {x}", p.display()))?;
        if !seen.insert(p.clone()) {
            continue;
        }
        let text = std::fs::read_to_string(&p).map_err(|x| x.to_string())?;
        let id = names.len() as u32;
        let shown = match &e.alias {
            Some((dir, real)) if p.starts_with(dir) => {
                format!("{real}/{}", p.strip_prefix(dir).unwrap().display())
            }
            _ => p.strip_prefix(root()).unwrap_or(&p).display().to_string(),
        };
        names.push(shown);
        let used = contract_syntax::parse_source(&text, id).map_err(|x| x.message)?;
        todo.extend(uses(&used, Some(&p)));
        queue.push((used, Some(p)));
    }
    for (used, _) in queue {
        for c in used.components {
            if !file.components.iter().any(|x| x.name == c.name) {
                file.components.push(c);
            }
        }
        file.shapes.extend(used.shapes);
        file.fns.extend(used.fns);
    }
    Ok((file, names))
}

/// Every authored action of the entry, each lifted instance walked and
/// their findings joined.
pub fn actions(file: &File, names: &[String], seed: analysis::Seed) -> (Vec<Act>, Vec<String>) {
    let (exp, errors) = contract_syntax::expand_all(file, false);
    let errors: Vec<String> = errors.into_iter().map(|e| e.message).collect();
    let root = &exp.root;
    let mut program = program(file, root);
    program.seed = seed;
    let mut by_key: BTreeMap<String, Act> = BTreeMap::new();
    for (i, a) in root.actions.iter().enumerate() {
        let instance = exp.action_instances.get(i).copied().unwrap_or(0) as usize;
        let component = exp
            .instances
            .get(instance)
            .map(|x| x.component.clone())
            .unwrap_or_default();
        let name = analysis::base(&a.name).to_string();
        let authored = file
            .components
            .iter()
            .find(|c| c.name == component)
            .and_then(|c| c.actions.iter().find(|x| x.name == name));
        let span = authored.map_or(a.span, |x| x.span);
        let key = format!(
            "{}:{}",
            names.get(span.source_id as usize).map_or("?", |s| s),
            span.line
        );
        let params: Vec<String> = a.params.iter().map(|p| p.name.clone()).collect();
        let found = analysis::action(&program, &params, &a.body);
        let work = crate::workarounds::action(root, &a.body);
        let statements = authored.map_or(0, |x| count(&x.body));
        let lines = (
            span.source_id,
            span.line,
            authored.map_or(span.line, |x| last_line(&x.body).max(span.line)),
        );
        match by_key.get_mut(&key) {
            Some(act) => {
                join(&mut act.found, found);
                for s in work.temporary {
                    if !act.work.temporary.contains(&s) {
                        act.work.temporary.push(s);
                    }
                }
                for s in work.recomputed {
                    if !act.work.recomputed.contains(&s) {
                        act.work.recomputed.push(s);
                    }
                }
            }
            None => {
                by_key.insert(
                    key.clone(),
                    Act {
                        key,
                        name,
                        component,
                        found,
                        statements,
                        lines,
                        work,
                    },
                );
            }
        }
    }
    (by_key.into_values().collect(), errors)
}

/// The program's `change` tasks that sequence a second turn after a write,
/// and whether any of its names is `old`.
pub fn program_facts(file: &File) -> (Vec<(String, String)>, bool) {
    let (exp, _) = contract_syntax::expand_all(file, false);
    let mut names: Vec<String> = file.fns.iter().map(|f| f.name.clone()).collect();
    for c in &file.components {
        names.extend(c.states.iter().map(|s| s.name.clone()));
        names.extend(c.derives.iter().map(|s| s.name.clone()));
        names.extend(c.props.iter().map(|s| s.name.clone()));
        names.extend(c.actions.iter().map(|s| s.name.clone()));
        for a in &c.actions {
            names.extend(a.params.iter().map(|s| s.name.clone()));
            let mut stack: Vec<&Stmt> = a.body.iter().collect();
            while let Some(s) = stack.pop() {
                match s {
                    Stmt::Let { name, .. } => names.push(name.clone()),
                    Stmt::If {
                        then, otherwise, ..
                    } => stack.extend(then.iter().chain(otherwise)),
                    Stmt::Match { some, none, .. } => {
                        names.push(some.0.clone());
                        stack.extend(some.1.iter().chain(none));
                    }
                    _ => {}
                }
            }
        }
    }
    (
        crate::workarounds::sequenced(&exp.root),
        names.iter().any(|n| n == "old"),
    )
}

fn join(into: &mut analysis::Found, from: analysis::Found) {
    into.writes = into.writes.max(from.writes);
    for f in from.flags {
        if !into
            .flags
            .iter()
            .any(|x| x.read == f.read && x.write == f.write && x.slot == f.slot)
        {
            into.flags.push(f);
        }
    }
    for s in from.self_updates {
        if !into.self_updates.contains(&s) {
            into.self_updates.push(s);
        }
    }
    for d in from.double_writes {
        if !into.double_writes.iter().any(|x| x.1 == d.1 && x.2 == d.2) {
            into.double_writes.push(d);
        }
    }
    for s in from.capture_after_call {
        if !into.capture_after_call.contains(&s) {
            into.capture_after_call.push(s);
        }
    }
}

/// What the walk needs from the program: slots, derives and their slots,
/// and where authored actions and derives are written.
pub fn program(file: &File, root: &Component) -> Program {
    let slots: BTreeSet<String> = root
        .states
        .iter()
        .map(|s| s.name.clone())
        .chain(root.mutations.iter().map(|m| m.name.clone()))
        .collect();
    let mut direct: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let derive_names: BTreeSet<String> = root.derives.iter().map(|d| d.name.clone()).collect();
    for d in &root.derives {
        let mut names = BTreeSet::new();
        analysis::visit(&d.expr, &mut |x| {
            if let Expr::Ident(n, _) = x {
                if slots.contains(n) || derive_names.contains(n) {
                    names.insert(n.clone());
                }
            }
        });
        direct.insert(d.name.clone(), names);
    }
    // Through other derives, to a fixed point.
    let mut derives = direct.clone();
    loop {
        let mut changed = false;
        for d in derive_names.iter() {
            let reach: BTreeSet<String> = derives[d]
                .iter()
                .flat_map(|n| {
                    derives
                        .get(n)
                        .cloned()
                        .unwrap_or_else(|| [n.clone()].into())
                })
                .chain(derives[d].iter().cloned())
                .collect();
            if reach.len() != derives[d].len() {
                derives.insert(d.clone(), reach);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    for v in derives.values_mut() {
        v.retain(|n| slots.contains(n));
    }
    let mut actions = Vec::new();
    let mut derive_lines = Vec::new();
    for c in &file.components {
        for a in &c.actions {
            actions.push((
                a.span.source_id,
                a.span.line,
                last_line(&a.body).max(a.span.line),
            ));
        }
        for d in &c.derives {
            let mut last = d.span.line;
            analysis::visit(&d.expr, &mut |x| last = last.max(x.span().line));
            derive_lines.push((d.span.source_id, d.span.line, last, d.name.clone()));
        }
    }
    Program {
        slots,
        derives,
        actions,
        derive_lines,
        seed: analysis::Seed::None,
    }
}

fn last_line(body: &[Stmt]) -> u32 {
    let mut last = 0;
    for s in body {
        last = last.max(s.span().line);
        let mut see = |e: &Expr| analysis::visit(e, &mut |x| last = last.max(x.span().line));
        match s {
            Stmt::Let { expr, .. } | Stmt::Assign { expr, .. } => see(expr),
            Stmt::Command { args, .. } | Stmt::Send { args, .. } => args.iter().for_each(&mut see),
            Stmt::If {
                cond,
                then,
                otherwise,
                ..
            } => {
                see(cond);
                last = last.max(last_line(then)).max(last_line(otherwise));
            }
            Stmt::Match {
                subject,
                some,
                none,
                ..
            } => {
                see(subject);
                last = last.max(last_line(&some.1)).max(last_line(none));
            }
            Stmt::Refresh { .. } | Stmt::Call { .. } => {}
        }
    }
    last
}

/// Statements in an authored body, nested ones included.
pub fn count(body: &[Stmt]) -> usize {
    body.iter()
        .map(|s| {
            1 + match s {
                Stmt::If {
                    then, otherwise, ..
                } => count(then) + count(otherwise),
                Stmt::Match { some, none, .. } => count(&some.1) + count(none),
                _ => 0,
            }
        })
        .sum()
}

/// Every authored action of one program text, walked with `seed`; the
/// fixtures' path, which is the census's path for a text entry.
pub fn walk_text(text: &str, seed: analysis::Seed) -> Result<Vec<Act>, String> {
    let e = Entry {
        source: "fixture",
        alias: None,
        name: "fixture".into(),
        path: None,
        text: text.into(),
    };
    accepted(&e)?;
    let (file, names) = load(&e)?;
    let (acts, errors) = actions(&file, &names, seed);
    match errors.is_empty() {
        true => Ok(acts),
        false => Err(errors.join("; ")),
    }
}

/// `line:col` of a span, for reports.
pub fn at(names: &[String], s: Span) -> String {
    format!(
        "{}:{}:{}",
        names.get(s.source_id as usize).map_or("?", |x| x),
        s.line,
        s.col
    )
}
