//! The draft rule's result, computed by the existing runner.
//!
//! An action is rewritten so that, under today's snapshot rule, it computes
//! what the draft rule would: each assignment `x = e` becomes
//! `let dr4ftN = e'` and `x = dr4ftN`, and every later read of `x` in the
//! binding's block, or of a derive of the same component that depends on
//! `x`, reads `dr4ftN` (a derive read becomes its body, parenthesized, with
//! the same substitution). `e'` is `e` with the substitution already made.
//! Only the rewritten action changes. The original and the rewrite are run
//! on the same script (the program's `test` blocks, or the difftest's
//! exploration of a program without them) and their observations and data
//! transcripts compared.
//!
//! The rewrite is textual over the authored root file, and refuses what it
//! cannot express: a statement over several lines, a read reached only
//! through a call, or a read after a write in a branch it does not lexically
//! follow.

use crate::analysis::{self, Flag};
use contract_difftest::{observe, oracle, script};
use contract_syntax::{Component, Expr, File, Span, Stmt};
use std::collections::{BTreeMap, BTreeSet};

/// The rewritten root text, or why the action cannot be rewritten.
pub fn rewrite(
    text: &str,
    file: &File,
    component: &str,
    action: &str,
    flags: &[Flag],
) -> Result<String, String> {
    let c = file
        .components
        .iter()
        .find(|c| c.name == component)
        .ok_or("component not found")?;
    let a = c
        .actions
        .iter()
        .find(|x| x.name == action)
        .ok_or("action not found")?;
    if a.span.source_id != 0 {
        return Err("action in a used file".into());
    }
    if flags.iter().any(|f| f.across_call) {
        return Err("a read reached through a call".into());
    }
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let mut r = Rewriter {
        c,
        lines: lines.clone(),
        edits: BTreeMap::new(),
        splits: BTreeMap::new(),
        fresh: 0,
        covered: BTreeSet::new(),
        names: BTreeSet::new(),
    };
    let mut scope = Vec::new();
    r.block(&a.body, &mut scope)?;
    for f in flags {
        let by_name = match &f.via {
            analysis::Via::Derive(d) | analysis::Via::ChildDerive(d) => {
                r.names.contains(analysis::base(d))
            }
            _ => false,
        };
        if f.read.source_id == 0 && !by_name && !r.covered.contains(&(f.read.line, f.read.col)) {
            return Err(format!(
                "read at line {} not lexically after its write",
                f.read.line
            ));
        }
    }
    for (line, mut edits) in r.edits {
        edits.sort_by_key(|e| std::cmp::Reverse(e.0));
        let l = &mut lines[line as usize - 1];
        for (col, end, with) in edits {
            l.replace_range(col as usize - 1..end as usize - 1, &with);
        }
    }
    for (line, (col, name)) in r.splits.into_iter().rev() {
        let l = lines[line as usize - 1].clone();
        let indent = &l[..col as usize - 1];
        let rest = &l[col as usize - 1..];
        let (target, rhs) = rest.split_once(" = ").ok_or("no assignment on the line")?;
        lines[line as usize - 1] = format!("{indent}let {name} = {rhs}\n{indent}{target} = {name}");
    }
    Ok(lines.join("\n") + "\n")
}

struct Rewriter<'a> {
    c: &'a Component,
    /// The root text's lines, where a derive's body is read.
    lines: Vec<String>,
    /// Per line: (col, end col, replacement).
    edits: BTreeMap<u32, Vec<(u32, u32, String)>>,
    /// Assignment lines to split: line → (target's col, binding).
    splits: BTreeMap<u32, (u32, String)>,
    fresh: usize,
    covered: BTreeSet<(u32, u32)>,
    /// Derives whose reads were substituted.
    names: BTreeSet<String>,
}

type Scope = Vec<(String, String)>;

impl Rewriter<'_> {
    fn block(&mut self, body: &[Stmt], scope: &mut Scope) -> Result<(), String> {
        let depth = scope.len();
        for s in body {
            self.stmt(s, scope)?;
        }
        scope.truncate(depth);
        Ok(())
    }

    fn stmt(&mut self, s: &Stmt, scope: &mut Scope) -> Result<(), String> {
        let line = s.span().line;
        let one_line = |e: &Expr| {
            let mut ok = true;
            analysis::visit(e, &mut |x| ok &= x.span().line == line);
            if ok {
                Ok(())
            } else {
                Err(format!("statement at line {line} spans lines"))
            }
        };
        match s {
            Stmt::Let { expr, .. } => {
                one_line(expr)?;
                self.expr(expr, scope);
            }
            Stmt::Assign { target, expr, span } => {
                one_line(expr)?;
                self.expr(expr, scope);
                self.fresh += 1;
                let name = format!("dr4ft{}", self.fresh);
                self.splits.insert(span.line, (span.col, name.clone()));
                scope.push((target.clone(), name));
            }
            Stmt::Command { args, .. } | Stmt::Send { args, .. } => {
                for a in args {
                    one_line(a)?;
                    self.expr(a, scope);
                }
            }
            Stmt::Refresh { .. } => {}
            Stmt::If {
                cond,
                then,
                otherwise,
                ..
            } => {
                one_line(cond)?;
                self.expr(cond, scope);
                self.block(then, scope)?;
                self.block(otherwise, scope)?;
            }
            Stmt::Match {
                subject,
                some,
                none,
                ..
            } => {
                one_line(subject)?;
                self.expr(subject, scope);
                self.block(&some.1, scope)?;
                self.block(none, scope)?;
            }
            Stmt::Call { .. } => return Err("an expanded call in the authored body".into()),
        }
        Ok(())
    }

    fn expr(&mut self, e: &Expr, scope: &Scope) {
        let mut found = Vec::new();
        analysis::visit(e, &mut |x| {
            if let Expr::Ident(n, s) = x {
                found.push((n.clone(), *s));
            }
        });
        for (n, s) in found {
            if let Some(with) = self.substitute(&n, scope, 0) {
                self.covered.insert((s.line, s.col));
                self.names.insert(n.clone());
                self.edits
                    .entry(s.line)
                    .or_default()
                    .push((s.col, s.end_col, with));
            }
        }
    }

    /// What a read of `name` becomes under the draft, if anything.
    fn substitute(&self, name: &str, scope: &Scope, depth: usize) -> Option<String> {
        if let Some((_, b)) = scope.iter().rev().find(|(n, _)| n == name) {
            return Some(b.clone());
        }
        let d = self.c.derives.iter().find(|d| d.name == name)?;
        if depth > 8 {
            return None;
        }
        let mut idents = Vec::new();
        analysis::visit(&d.expr, &mut |x| {
            if let Expr::Ident(n, s) = x {
                idents.push((n.clone(), *s));
            }
        });
        let changed: Vec<(Span, String)> = idents
            .iter()
            .filter_map(|(n, s)| self.substitute(n, scope, depth + 1).map(|w| (*s, w)))
            .collect();
        if changed.is_empty() {
            return None;
        }
        let body = derive_body(&self.lines, d)?;
        let (line, mut text, start) = body;
        let mut changed = changed;
        changed.sort_by_key(|(s, _)| std::cmp::Reverse(s.col));
        for (s, w) in changed {
            if s.line != line {
                return None;
            }
            let a = s.col as usize - 1 - start;
            let b = s.end_col as usize - 1 - start;
            text.replace_range(a..b, &w);
        }
        Some(format!("({text})"))
    }
}

/// A one-line derive's body: its line, text, and the byte offset of the
/// body in that line. Read from the derive's own source line.
fn derive_body(lines: &[String], d: &contract_syntax::Binding) -> Option<(u32, String, usize)> {
    let line = d.span.line;
    let mut single = true;
    analysis::visit(&d.expr, &mut |x| single &= x.span().line == line);
    if !single {
        return None;
    }
    let text = lines.get(line as usize - 1)?;
    let at = text.find(&format!("derive {} = ", d.name))? + format!("derive {} = ", d.name).len();
    Some((line, text[at..].to_string(), at))
}

/// The root text with a command first in the action, which shows in the
/// observation whenever the action runs.
pub fn probe(text: &str, file: &File, component: &str, action: &str) -> Option<String> {
    let c = file.components.iter().find(|c| c.name == component)?;
    let a = c.actions.iter().find(|x| x.name == action)?;
    let first = a.body.first()?.span();
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let l = lines.get_mut(first.line as usize - 1)?;
    let indent = l[..l.len() - l.trim_start().len()].to_string();
    *l = format!("{indent}copyText(\"dr4ft-probe\")\n{l}");
    Some(lines.join("\n") + "\n")
}

/// The program's observation under its scripts: every case's lines and
/// data transcript, or the refusal.
pub fn observe(
    name: &str,
    text: &str,
    path: Option<&std::path::Path>,
) -> Result<Vec<String>, String> {
    let mut cases = script::scripted(name, text, path)?;
    if cases.is_empty() {
        cases = vec![contract_difftest::explore(name, text, path)];
    }
    let mut out = Vec::new();
    for s in cases {
        let mut case = s.case.clone();
        case.source = text.to_string();
        let plan = contract_difftest::compile(&case)?;
        let o = oracle::Oracle::for_case(&plan, &case);
        let (lines, data) = observe::run(plan, o, &case.events);
        out.push(format!("== case {}", case.name));
        out.extend(lines);
        out.push(data.map_or_else(String::new, |d| d.text()));
    }
    Ok(out)
}
