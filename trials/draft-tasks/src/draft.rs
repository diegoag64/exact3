//! Arm D on today's compiler and runner: a program written under the draft
//! rule (a read after a write in one action sees the write; `old(e)` reads
//! the state from before the action) is rewritten so that today's snapshot
//! rule computes the same thing.
//!
//! Each read of a name an earlier statement of the action assigned takes the
//! assigned expression instead, parenthesized, with the reads in it already
//! substituted and its `let` locals inlined; a read of a derive over such a
//! name takes the derive's body, substituted the same way. A write in one arm
//! of an `if` is read after it as `(cond ? then : else)`, and one in an arm
//! of a `match` as the `match` expression. `old(e)` becomes `   (e)`: three
//! spaces keep every column, so a diagnostic about the author's text points
//! at the author's text. Every edit is inside one line, so line numbers are
//! the author's too.
//!
//! What the rewrite cannot express, it refuses, and the arm cannot run the
//! program ([`CANNOT`]).

use crate::print;
use contract_syntax::{Component, Expr, Span, Stmt, TemplatePart};
use std::collections::{BTreeMap, BTreeSet};

/// The shapes the rewrite refuses, each a "cannot run" cause.
pub const CANNOT: &[&str] = &[
    "a called action reads a name the caller wrote before the call",
    "a read of a name a called action wrote",
    "a read of a prop after the action called an action prop",
    "a substituted value would be captured by a callback's parameter",
    "a program in several files",
];

/// A fault seeded in the rewrite, for the check that must refuse it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seed {
    /// The rewrite as written.
    None,
    /// A write inside an `if` or `match` arm is forgotten after it.
    BranchDropped,
    /// `old(e)` is read through the draft, as a plain read would be.
    OldIgnored,
    /// A derive over a written name is read as it stood.
    DeriveSkipped,
    /// After an `if`, the `then` arm's value is taken whatever the condition.
    ThenOnly,
    /// A call after a write is run as though the callee saw the write.
    CallsAllowed,
}

/// The program with `old(` written as `   (` inside actions, and nothing
/// else changed: today's rule, the author's columns.
pub fn plain(text: &str) -> Result<String, String> {
    run(text, false, Seed::None)
}

/// The program rewritten to compute the draft rule under today's rule.
pub fn rewrite(text: &str, seed: Seed) -> Result<String, String> {
    run(text, true, seed)
}

fn run(text: &str, draft: bool, seed: Seed) -> Result<String, String> {
    let file = contract_syntax::parse_source(text, 0).map_err(|e| e.message)?;
    if file
        .uses
        .iter()
        .any(|u| u.path.starts_with("./") || u.path.starts_with("../"))
    {
        return Err(CANNOT[4].into());
    }
    let mut edits: Vec<(u32, u32, u32, String)> = Vec::new();
    for c in file.components.iter().filter(|c| c.span.source_id == 0) {
        for a in &c.actions {
            let mut r = Rewriter {
                c,
                draft,
                seed,
                scope: BTreeMap::new(),
                lets: BTreeMap::new(),
                locals: a.params.iter().map(|p| p.name.clone()).collect(),
                opaque: BTreeSet::new(),
                edits: Vec::new(),
            };
            r.block(&a.body)?;
            edits.extend(r.edits);
        }
    }
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    edits.sort_by(|a, b| (b.0, b.1).cmp(&(a.0, a.1)));
    edits.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);
    for (line, col, end, with) in edits {
        let l = &mut lines[line as usize - 1];
        l.replace_range(col as usize - 1..end as usize - 1, &with);
    }
    Ok(lines.join("\n") + "\n")
}

struct Rewriter<'a> {
    c: &'a Component,
    draft: bool,
    seed: Seed,
    /// Each name the action has written, and its draft value.
    scope: BTreeMap<String, Expr>,
    /// Each `let` in scope, and its value (substituted), for inlining.
    lets: BTreeMap<String, Expr>,
    /// Parameters, `let`s and `match` names: never state.
    locals: BTreeSet<String>,
    /// Names a read of which the rewrite cannot express, and why.
    opaque: BTreeSet<(String, usize)>,
    edits: Vec<(u32, u32, u32, String)>,
}

impl Rewriter<'_> {
    fn block(&mut self, body: &[Stmt]) -> Result<(), String> {
        let (lets, locals) = (self.lets.clone(), self.locals.clone());
        for s in body {
            self.stmt(s)?;
        }
        self.lets = lets;
        self.locals = locals;
        Ok(())
    }

    fn stmt(&mut self, s: &Stmt) -> Result<(), String> {
        match s {
            Stmt::Let { name, expr, .. } => {
                self.mark(expr, &BTreeSet::new())?;
                let v = self.value(expr, &BTreeSet::new(), true)?;
                self.lets.insert(name.clone(), v);
                self.locals.insert(name.clone());
            }
            Stmt::Assign { target, expr, .. } => {
                self.mark(expr, &BTreeSet::new())?;
                let v = self.value(expr, &BTreeSet::new(), true)?;
                if self.draft {
                    self.scope.insert(target.clone(), v);
                }
            }
            Stmt::Command { name, args, .. } => {
                for a in args {
                    self.mark(a, &BTreeSet::new())?;
                }
                self.call(name)?;
            }
            Stmt::Send { args, .. } => {
                for a in args {
                    self.mark(a, &BTreeSet::new())?;
                }
            }
            Stmt::Refresh { .. } => {}
            Stmt::If {
                cond,
                then,
                otherwise,
                ..
            } => {
                self.mark(cond, &BTreeSet::new())?;
                let c = self.value(cond, &BTreeSet::new(), true)?;
                let before = self.scope.clone();
                self.block(then)?;
                let after_then = std::mem::replace(&mut self.scope, before.clone());
                self.block(otherwise)?;
                let after_else = std::mem::replace(&mut self.scope, before.clone());
                self.merge(&before, after_then, after_else, |t, e| {
                    Expr::Ternary(Box::new(c.clone()), Box::new(t), Box::new(e), Span::default())
                });
            }
            Stmt::Match {
                subject, some, none, ..
            } => {
                self.mark(subject, &BTreeSet::new())?;
                let sub = self.value(subject, &BTreeSet::new(), true)?;
                let before = self.scope.clone();
                let locals = self.locals.clone();
                self.locals.insert(some.0.clone());
                self.block(&some.1)?;
                self.locals = locals;
                let after_some = std::mem::replace(&mut self.scope, before.clone());
                self.block(none)?;
                let after_none = std::mem::replace(&mut self.scope, before.clone());
                let var = some.0.clone();
                self.merge(&before, after_some, after_none, |s, n| Expr::Match {
                    subject: Box::new(sub.clone()),
                    var: var.clone(),
                    some: Box::new(s),
                    none: Box::new(n),
                    span: Span::default(),
                });
            }
            Stmt::Call { .. } => return Err("an expanded call in an authored body".into()),
        }
        Ok(())
    }

    /// After a branch: each name either arm wrote is read as the branch's
    /// expression of the two arms' values.
    fn merge(
        &mut self,
        before: &BTreeMap<String, Expr>,
        a: BTreeMap<String, Expr>,
        b: BTreeMap<String, Expr>,
        join: impl Fn(Expr, Expr) -> Expr,
    ) {
        if self.seed == Seed::BranchDropped {
            return;
        }
        let names: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
        let at = |m: &BTreeMap<String, Expr>, n: &str| {
            m.get(n)
                .or_else(|| before.get(n))
                .cloned()
                .unwrap_or_else(|| Expr::Ident(n.to_string(), Span::default()))
        };
        for n in names {
            let (x, y) = (at(&a, n), at(&b, n));
            let v = if self.seed == Seed::ThenOnly {
                x
            } else if x == y {
                x
            } else {
                join(x, y)
            };
            self.scope.insert(n.clone(), v);
        }
    }

    /// A statement naming an action is a call: the callee runs in the
    /// caller's commit, so under the draft it would see the caller's writes
    /// and the caller its writes. Neither is expressible as a substitution.
    fn call(&mut self, name: &str) -> Result<(), String> {
        if self.c.props.iter().any(|p| p.name == name) || self.c.injects.iter().any(|p| p.name == name) {
            for p in self.c.props.iter().chain(&self.c.injects) {
                self.opaque.insert((p.name.clone(), 2));
            }
            return Ok(());
        }
        if !self.c.actions.iter().any(|a| a.name == name) || !self.draft {
            return Ok(());
        }
        let (reads, writes) = self.effects(name, 0);
        let written: BTreeSet<&String> = self.scope.keys().collect();
        if self.seed != Seed::CallsAllowed && reads.iter().any(|r| written.contains(r)) {
            return Err(CANNOT[0].into());
        }
        if self.seed != Seed::CallsAllowed {
            for w in writes {
                self.opaque.insert((w, 1));
            }
        }
        Ok(())
    }

    /// The state an action reads (through derives) and writes, with its callees'.
    fn effects(&self, name: &str, depth: usize) -> (BTreeSet<String>, BTreeSet<String>) {
        let (mut reads, mut writes) = (BTreeSet::new(), BTreeSet::new());
        let Some(a) = self.c.actions.iter().find(|a| a.name == name) else {
            return (reads, writes);
        };
        if depth > 16 {
            return (reads, writes);
        }
        let mut names = BTreeSet::new();
        stmts_idents(&a.body, &mut names, &mut writes);
        for n in names {
            if self.c.actions.iter().any(|x| x.name == n) {
                let (r, w) = self.effects(&n, depth + 1);
                reads.extend(r);
                writes.extend(w);
            } else {
                self.reach(&n, &mut reads, 0);
            }
        }
        (reads, writes)
    }

    /// A name and, for a derive, every name its body reaches.
    fn reach(&self, n: &str, out: &mut BTreeSet<String>, depth: usize) {
        if !out.insert(n.to_string()) || depth > 16 {
            return;
        }
        if let Some(d) = self.c.derives.iter().find(|d| d.name == n) {
            let mut ids = BTreeSet::new();
            idents(&d.expr, &mut ids);
            for i in ids {
                self.reach(&i, out, depth + 1);
            }
        }
    }

    /// Record an edit at every read in `e` the draft changes, and at `old`.
    fn mark(&mut self, e: &Expr, bound: &BTreeSet<String>) -> Result<(), String> {
        match e {
            Expr::Ident(n, s) => {
                let v = self.value(e, bound, false)?;
                if !matches!(&v, Expr::Ident(m, _) if m == n) {
                    let mut free = BTreeSet::new();
                    idents(&v, &mut free);
                    if free.iter().any(|f| bound.contains(f)) {
                        return Err(CANNOT[3].into());
                    }
                    self.edits
                        .push((s.line, s.col, s.end_col, format!("({})", print::expr(&v))));
                }
            }
            Expr::Call(name, args, s) if name == "old" && args.len() == 1 => {
                self.edits.push((s.line, s.col, s.end_col, "   ".into()));
                if self.seed == Seed::OldIgnored {
                    self.mark(&args[0], bound)?;
                }
            }
            Expr::Arrow { params, body, .. } => {
                let mut b = bound.clone();
                b.extend(params.iter().cloned());
                self.mark(body, &b)?;
            }
            Expr::Match {
                subject,
                var,
                some,
                none,
                ..
            } => {
                self.mark(subject, bound)?;
                let mut b = bound.clone();
                b.insert(var.clone());
                self.mark(some, &b)?;
                self.mark(none, bound)?;
            }
            _ => {
                for c in children(e) {
                    self.mark(c, bound)?;
                }
            }
        }
        Ok(())
    }

    /// `e` as the draft rule reads it here, written in today's terms.
    /// `inline` also replaces each `let` by its value, for a value that is
    /// carried past the `let`'s block.
    fn value(&self, e: &Expr, bound: &BTreeSet<String>, inline: bool) -> Result<Expr, String> {
        self.value_at(e, bound, inline, 0)
    }

    fn value_at(
        &self,
        e: &Expr,
        bound: &BTreeSet<String>,
        inline: bool,
        depth: usize,
    ) -> Result<Expr, String> {
        let go = |x: &Expr, b: &BTreeSet<String>| self.value_at(x, b, inline, depth);
        Ok(match e {
            Expr::Ident(n, _) if bound.contains(n) => e.clone(),
            Expr::Ident(n, _) if depth == 0 && self.locals.contains(n) => match self.lets.get(n) {
                Some(v) if inline => v.clone(),
                _ => e.clone(),
            },
            Expr::Ident(n, _) => {
                if let Some((_, why)) = self.opaque.iter().find(|(o, _)| o == n) {
                    return Err(CANNOT[*why].into());
                }
                if let Some(v) = self.scope.get(n) {
                    return Ok(v.clone());
                }
                match self.c.derives.iter().find(|d| d.name == *n) {
                    Some(d) if depth < 16 && self.seed != Seed::DeriveSkipped => {
                        let v = self.value_at(&d.expr, &BTreeSet::new(), false, depth + 1)?;
                        if v == d.expr {
                            e.clone()
                        } else {
                            v
                        }
                    }
                    _ => e.clone(),
                }
            }
            Expr::Call(name, args, _) if name == "old" && args.len() == 1 && self.draft => {
                if self.seed == Seed::OldIgnored {
                    go(&args[0], bound)?
                } else {
                    args[0].clone()
                }
            }
            Expr::Template(parts, s) => Expr::Template(
                parts
                    .iter()
                    .map(|p| match p {
                        TemplatePart::Text(t) => Ok(TemplatePart::Text(t.clone())),
                        TemplatePart::Expr(x) => go(x, bound).map(TemplatePart::Expr),
                    })
                    .collect::<Result<_, String>>()?,
                *s,
            ),
            Expr::List(items, s) => Expr::List(
                items.iter().map(|x| go(x, bound)).collect::<Result<_, _>>()?,
                *s,
            ),
            Expr::Some(x, s) => Expr::Some(Box::new(go(x, bound)?), *s),
            Expr::Member(x, f, s) => Expr::Member(Box::new(go(x, bound)?), f.clone(), *s),
            Expr::Call(n, args, s) => Expr::Call(
                n.clone(),
                args.iter().map(|x| go(x, bound)).collect::<Result<_, _>>()?,
                *s,
            ),
            Expr::NamedArg(n, x, s) => Expr::NamedArg(n.clone(), Box::new(go(x, bound)?), *s),
            Expr::Unary(op, x, s) => Expr::Unary(*op, Box::new(go(x, bound)?), *s),
            Expr::Binary(op, a, b, s) => {
                Expr::Binary(*op, Box::new(go(a, bound)?), Box::new(go(b, bound)?), *s)
            }
            Expr::Ternary(c, a, b, s) => Expr::Ternary(
                Box::new(go(c, bound)?),
                Box::new(go(a, bound)?),
                Box::new(go(b, bound)?),
                *s,
            ),
            Expr::Match {
                subject,
                var,
                some,
                none,
                span,
            } => {
                let mut b = bound.clone();
                b.insert(var.clone());
                Expr::Match {
                    subject: Box::new(go(subject, bound)?),
                    var: var.clone(),
                    some: Box::new(go(some, &b)?),
                    none: Box::new(go(none, bound)?),
                    span: *span,
                }
            }
            Expr::Arrow { params, body, span } => {
                let mut b = bound.clone();
                b.extend(params.iter().cloned());
                Expr::Arrow {
                    params: params.clone(),
                    body: Box::new(go(body, &b)?),
                    span: *span,
                }
            }
            _ => e.clone(),
        })
    }
}

fn children(e: &Expr) -> Vec<&Expr> {
    match e {
        Expr::Template(parts, _) => parts
            .iter()
            .filter_map(|p| match p {
                TemplatePart::Expr(x) => Some(x),
                TemplatePart::Text(_) => None,
            })
            .collect(),
        Expr::List(items, _) | Expr::Call(_, items, _) => items.iter().collect(),
        Expr::Some(x, _) | Expr::Member(x, _, _) | Expr::NamedArg(_, x, _) | Expr::Unary(_, x, _) => {
            vec![x]
        }
        Expr::Binary(_, a, b, _) => vec![a, b],
        Expr::Ternary(c, a, b, _) => vec![c, a, b],
        Expr::Match {
            subject, some, none, ..
        } => vec![subject, some, none],
        Expr::Arrow { body, .. } => vec![body],
        Expr::Let { value, body, .. } => vec![value, body],
        Expr::Typed(x, _, _) => vec![x],
        _ => Vec::new(),
    }
}

/// Every name an expression mentions.
fn idents(e: &Expr, out: &mut BTreeSet<String>) {
    if let Expr::Ident(n, _) = e {
        out.insert(n.clone());
    }
    for c in children(e) {
        idents(c, out);
    }
}

/// Every name a body's expressions mention and every name it assigns; a
/// called action is mentioned by name.
fn stmts_idents(body: &[Stmt], names: &mut BTreeSet<String>, writes: &mut BTreeSet<String>) {
    for s in body {
        match s {
            Stmt::Let { expr, .. } => idents(expr, names),
            Stmt::Assign { target, expr, .. } => {
                idents(expr, names);
                writes.insert(target.clone());
            }
            Stmt::Command { name, args, .. } => {
                names.insert(name.clone());
                args.iter().for_each(|a| idents(a, names));
            }
            Stmt::Send { args, .. } => args.iter().for_each(|a| idents(a, names)),
            Stmt::Refresh { .. } | Stmt::Call { .. } => {}
            Stmt::If {
                cond,
                then,
                otherwise,
                ..
            } => {
                idents(cond, names);
                stmts_idents(then, names, writes);
                stmts_idents(otherwise, names, writes);
            }
            Stmt::Match {
                subject, some, none, ..
            } => {
                idents(subject, names);
                stmts_idents(&some.1, names, writes);
                stmts_idents(none, names, writes);
            }
        }
    }
}
