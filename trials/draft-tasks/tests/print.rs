//! The printer, where it can be wrong: every expression of every action and
//! derive in the semantics corpus and the apps, printed and parsed again,
//! is the same tree.

use contract_syntax::{Expr, Stmt};

fn shape(e: &Expr) -> String {
    let d = format!("{e:?}");
    let mut out = String::new();
    let mut rest = d.as_str();
    while let Some(i) = rest.find("Span {") {
        out.push_str(&rest[..i]);
        let j = rest[i..].find('}').unwrap();
        rest = &rest[i + j + 1..];
    }
    out.push_str(rest);
    out
}

fn exprs(body: &[Stmt], out: &mut Vec<Expr>) {
    for s in body {
        match s {
            Stmt::Let { expr, .. } | Stmt::Assign { expr, .. } => out.push(expr.clone()),
            Stmt::Command { args, .. } | Stmt::Send { args, .. } => out.extend(args.iter().cloned()),
            Stmt::If { cond, then, otherwise, .. } => {
                out.push(cond.clone());
                exprs(then, out);
                exprs(otherwise, out);
            }
            Stmt::Match { subject, some, none, .. } => {
                out.push(subject.clone());
                exprs(&some.1, out);
                exprs(none, out);
            }
            _ => {}
        }
    }
}

#[test]
fn every_corpus_expression_prints_and_parses_back() {
    let root = draft_reads::population::root();
    let mut files = Vec::new();
    for d in ["semantics/corpus", "apps"] {
        files.extend(draft_reads::population::files(&root.join(d)));
    }
    let (mut checked, mut failed) = (0, Vec::new());
    for f in files {
        let text = std::fs::read_to_string(&f).unwrap();
        let Ok(file) = contract_syntax::parse_source(&text, 0) else { continue };
        let mut all = Vec::new();
        for c in &file.components {
            for a in &c.actions {
                exprs(&a.body, &mut all);
            }
            all.extend(c.derives.iter().map(|d| d.expr.clone()));
        }
        for e in all {
            let printed = draft_tasks::print::expr(&e);
            // A named argument stands only in a call.
            let named = matches!(e, Expr::NamedArg(..));
            let wrapped = if named { format!("f({printed})") } else { printed.clone() };
            let src = format!("component App\n  derive zz = {wrapped}\n  view\n    column\n");
            let back = contract_syntax::parse_source(&src, 0)
                .ok()
                .and_then(|p| p.components.first().and_then(|c| c.derives.first().map(|d| d.expr.clone())))
                .map(|b| match b {
                    Expr::Call(_, mut args, _) if named => args.remove(0),
                    b => b,
                });
            checked += 1;
            if back.as_ref().map(shape) != Some(shape(&e)) {
                failed.push(format!("{}: {printed}", f.display()));
            }
        }
    }
    assert!(checked > 1000, "only {checked} expressions");
    assert!(failed.is_empty(), "{} of {checked}:\n{}", failed.len(), failed.join("\n"));
}
