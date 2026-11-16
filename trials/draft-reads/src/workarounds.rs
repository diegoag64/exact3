//! Places an action works around the snapshot rule: each is a place the
//! draft rule would have been simpler. Recognised by shape, over the
//! expanded action:
//!
//! - **Temporary:** `let v = e`, then `s = v` for a slot `s`, and `v` read
//!   again after that: the new value bound so it can be read.
//! - **Recomputed:** after `s = e` (or `s = v` of such a `let`), a later
//!   expression holds `e` again, or a derive's body with `s` replaced by `e`
//!   or `v`: the new value, or a derive of it, computed by hand.
//! - **Sequenced:** a `change` task keyed on a slot an action writes, whose
//!   own action reads that slot: a second turn that sees the first's write.

use crate::analysis::{shape, visit};
use contract_syntax::{Component, Expr, Span, Stmt, TaskKind};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default, Debug, Clone)]
pub struct Found {
    pub temporary: Vec<Span>,
    pub recomputed: Vec<Span>,
}

/// One expanded action's workarounds.
pub fn action(root: &Component, body: &[Stmt]) -> Found {
    let mut stmts = Vec::new();
    flatten(body, &mut stmts);
    let derives: Vec<(&str, &Expr)> = root
        .derives
        .iter()
        .map(|d| (d.name.as_str(), &d.expr))
        .collect();
    let slots: BTreeSet<&str> = root.states.iter().map(|s| s.name.as_str()).collect();
    let mut lets: BTreeMap<&str, &Expr> = BTreeMap::new();
    let mut out = Found::default();
    for (i, s) in stmts.iter().enumerate() {
        match s {
            Stmt::Let { name, expr, .. } => {
                lets.insert(name, expr);
            }
            Stmt::Assign { target, expr, span } if slots.contains(target.as_str()) => {
                let later = &stmts[i + 1..];
                // Temporary: `s = v` of a `let v`, `v` read again later.
                if let Expr::Ident(v, _) = expr {
                    if lets.contains_key(v.as_str()) && later.iter().any(|t| reads(t, v)) {
                        out.temporary.push(*span);
                    }
                }
                // Recomputed: the right side, or a derive of the new value, again.
                let value = match expr {
                    Expr::Ident(v, _) => lets.get(v.as_str()).copied().unwrap_or(expr),
                    other => other,
                };
                let mut wanted = Vec::new();
                if !trivial(value) {
                    wanted.push(shape(value));
                }
                for (_, body) in &derives {
                    if mentions(body, target) {
                        wanted.push(shape_with(body, target, &shape(value)));
                        if let Expr::Ident(v, _) = expr {
                            wanted.push(shape_with(body, target, v));
                        }
                    }
                }
                let hit = later.iter().any(|t| {
                    let mut hit = false;
                    for e in exprs(t) {
                        visit(e, &mut |x| hit |= !trivial(x) && wanted.contains(&shape(x)));
                    }
                    hit
                });
                if hit {
                    out.recomputed.push(*span);
                }
            }
            _ => {}
        }
    }
    out
}

/// `change` tasks keyed on a slot some action writes, whose action reads it:
/// (task, slot).
pub fn sequenced(root: &Component) -> Vec<(String, String)> {
    let mut written = BTreeSet::new();
    for a in &root.actions {
        for e in a.effects() {
            if !e.send {
                written.insert(e.target.to_string());
            }
        }
    }
    let mut out = Vec::new();
    for t in root.tasks.iter().filter(|t| t.kind == TaskKind::Change) {
        let Some(key) = &t.key else { continue };
        let Some(a) = root.actions.iter().find(|a| a.name == t.timer.1) else {
            continue;
        };
        let mut body = Vec::new();
        flatten(&a.body, &mut body);
        for slot in written.iter().filter(|s| mentions(key, s)) {
            if body.iter().any(|s| reads(s, slot)) {
                out.push((t.name.clone(), slot.clone()));
            }
        }
    }
    out
}

fn trivial(e: &Expr) -> bool {
    matches!(
        e,
        Expr::Number(..) | Expr::Str(..) | Expr::Bool(..) | Expr::None(_) | Expr::Ident(..)
    )
}

fn mentions(e: &Expr, name: &str) -> bool {
    let mut hit = false;
    visit(e, &mut |x| {
        hit |= matches!(x, Expr::Ident(n, _) if n == name)
    });
    hit
}

fn reads(s: &Stmt, name: &str) -> bool {
    exprs(s).iter().any(|e| mentions(e, name))
}

/// The expressions a statement evaluates itself (not its arms').
fn exprs(s: &Stmt) -> Vec<&Expr> {
    match s {
        Stmt::Let { expr, .. } | Stmt::Assign { expr, .. } => vec![expr],
        Stmt::Command { args, .. } | Stmt::Send { args, .. } => args.iter().collect(),
        Stmt::If { cond, .. } => vec![cond],
        Stmt::Match { subject, .. } => vec![subject],
        Stmt::Refresh { .. } | Stmt::Call { .. } => vec![],
    }
}

/// Every statement, arms and calls included, in order.
fn flatten<'a>(body: &'a [Stmt], out: &mut Vec<&'a Stmt>) {
    for s in body {
        out.push(s);
        match s {
            Stmt::If {
                then, otherwise, ..
            } => {
                flatten(then, out);
                flatten(otherwise, out);
            }
            Stmt::Match { some, none, .. } => {
                flatten(&some.1, out);
                flatten(none, out);
            }
            Stmt::Call { body, .. } => flatten(body, out),
            _ => {}
        }
    }
}

/// `shape(e)` with every free `name` printed as `with`.
fn shape_with(e: &Expr, name: &str, with: &str) -> String {
    let mut e = e.clone();
    replace(&mut e, name, with);
    shape(&e)
}

fn replace(e: &mut Expr, name: &str, with: &str) {
    match e {
        Expr::Ident(n, _) if n == name => *n = with.to_string(),
        Expr::Template(parts, _) => {
            for p in parts {
                if let contract_syntax::TemplatePart::Expr(x) = p {
                    replace(x, name, with);
                }
            }
        }
        Expr::List(xs, _) | Expr::Call(_, xs, _) => {
            xs.iter_mut().for_each(|x| replace(x, name, with))
        }
        Expr::Some(x, _)
        | Expr::Member(x, _, _)
        | Expr::NamedArg(_, x, _)
        | Expr::Unary(_, x, _)
        | Expr::Typed(x, _, _) => replace(x, name, with),
        Expr::Arrow { params, body, .. } if !params.iter().any(|p| p == name) => {
            replace(body, name, with)
        }
        Expr::Binary(_, a, b, _) => {
            replace(a, name, with);
            replace(b, name, with);
        }
        Expr::Ternary(a, b, c, _) => [a, b, c].into_iter().for_each(|x| replace(x, name, with)),
        Expr::Match {
            subject,
            var,
            some,
            none,
            ..
        } => {
            replace(subject, name, with);
            if var != name {
                replace(some, name, with);
            }
            replace(none, name, with);
        }
        Expr::Let {
            value,
            body,
            name: n,
            ..
        } => {
            replace(value, name, with);
            if n != name {
                replace(body, name, with);
            }
        }
        _ => {}
    }
}
