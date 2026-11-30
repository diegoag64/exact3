//! Which bindings a closure may hold by value (LLP 1189 §12.5, stage C3).
//!
//! A closure that reads another function's binding through a cell sees, at
//! every read, the binding's current value. It may hold a copy instead when
//! the copy can never differ from the binding:
//!
//! - Nothing assigns the binding. It is a `let`, a `const` or a parameter,
//!   and no reference to it writes (an assignment, an update, a destructuring
//!   target, a loop head that assigns). Its value changes only when its
//!   declaration runs. A parameter has one more writer, which is no
//!   reference: a `var` or a function declaration of its name in the body.
//!   Lowering records that as the symbol's `redeclared`, and the compiler
//!   keeps such a parameter in a cell.
//! - Every closure that reads it is made after its declaration has run. The
//!   closure that copies the binding out of its home function is the
//!   outermost function or class around the reference: an expression is made
//!   where it stands, a class when its definition is evaluated (its methods
//!   and field initializers with it), and a function declaration at the start
//!   of the block that holds it. That point must follow the declaration in
//!   the text. Within one run of the binding's block control only moves
//!   forward, and a later run makes the binding again, so a closure made
//!   after the declaration in the text is made after the declaration ran.
//!
//! Two declarations do not keep that order and are refused: one directly in a
//! `switch` case, which another case can jump past, and the head of a
//! `for`-`in` or `for`-`of`, whose binding is uninitialised while the loop's
//! subject is evaluated, so only a closure after the subject counts.
use oxc_ast::AstKind;
use oxc_semantic::{ScopeId, Semantic, SymbolId};
use oxc_span::GetSpan;

pub(super) fn held_by_value(s: &Semantic, id: SymbolId, home: ScopeId) -> bool {
    let scopes = s.scoping();
    let nodes = s.nodes();
    let declaration = scopes.symbol_declaration(id);
    let declared = match nodes.kind(declaration) {
        AstKind::VariableDeclarator(d) if scopes.symbol_flags(id).is_block_scoped() => {
            // The declarator's parent is its declaration; what holds that
            // says where the binding is made.
            match nodes.parent_kind(nodes.parent_id(declaration)) {
                AstKind::SwitchCase(_) => return false,
                AstKind::ForOfStatement(f) => f.right.span().end,
                AstKind::ForInStatement(f) => f.right.span().end,
                _ => d.span.end,
            }
        }
        AstKind::FormalParameter(p) => p.span.end,
        _ => return false,
    };
    let home = scopes.get_node_id(home);
    for reference in scopes.get_resolved_references(id) {
        if reference.is_write() {
            return false;
        }
        // The outermost closure between the reference and the home function.
        let mut made = None;
        for node in nodes.ancestor_ids(reference.node_id()) {
            if node == home {
                break;
            }
            match nodes.kind(node) {
                AstKind::ArrowFunctionExpression(f) => made = Some(f.span.start),
                AstKind::Class(c) => made = Some(c.span.start),
                AstKind::Function(f) if f.is_declaration() => {
                    made = Some(match nodes.parent_kind(node) {
                        AstKind::BlockStatement(b) => b.span.start,
                        AstKind::FunctionBody(b) => b.span.start,
                        _ => return false,
                    })
                }
                AstKind::Function(f) => made = Some(f.span.start),
                _ => {}
            }
        }
        if made.is_some_and(|at| at < declared) {
            return false;
        }
    }
    true
}
