//! Declaration choices survive value folding only in the development map.
use crate::{expr, LowerError, Lowerer};
use contract_syntax::{Expr, Span};
use contract_types::Scope;
use exact_plan::{asm::Asm, builder::PlanBuilder, Code, Plan};

#[derive(Clone, Debug)]
pub(crate) struct Input {
    pub name: Option<&'static str>,
    pub condition: Expr,
}
#[derive(Clone, Debug)]
pub(crate) struct Choice {
    pub candidates: Vec<Span>,
    pub value: Expr,
    pub inputs: Vec<Input>,
}
// Visit result leaves, keeping guards and lexical bindings intact.
fn leaves(e: &Expr, f: &impl Fn(&Expr) -> Expr) -> Expr {
    match e {
        Expr::Ternary(c, a, b, s) => Expr::Ternary(
            c.clone(),
            Box::new(leaves(a, f)),
            Box::new(leaves(b, f)),
            *s,
        ),
        Expr::Match {
            subject,
            var,
            some,
            none,
            span,
        } => Expr::Match {
            subject: subject.clone(),
            var: var.clone(),
            some: Box::new(leaves(some, f)),
            none: Box::new(leaves(none, f)),
            span: *span,
        },
        Expr::Let {
            name,
            value,
            body,
            span,
        } => Expr::Let {
            name: name.clone(),
            value: value.clone(),
            body: Box::new(leaves(body, f)),
            span: *span,
        },
        e => f(e),
    }
}
impl Choice {
    pub fn unwritten(span: Span) -> Self {
        Self {
            candidates: vec![],
            value: Expr::None(span),
            inputs: vec![],
        }
    }
    pub fn row(value: &Expr, span: Span) -> Self {
        Self {
            candidates: vec![span],
            value: leaves(value, &|e| match e {
                Expr::None(_) => e.clone(),
                _ => Expr::Number(0.0, span),
            }),
            inputs: vec![],
        }
    }
    pub fn choose(
        condition: Expr,
        mut yes: Self,
        mut no: Self,
        name: Option<&'static str>,
    ) -> Result<Self, LowerError> {
        let offset = yes.candidates.len() as f64;
        no.value = leaves(&no.value, &|e| match e {
            Expr::Number(n, s) => Expr::Number(n + offset, *s),
            _ => e.clone(),
        });
        yes.candidates.extend(no.candidates);
        let span = condition.span();
        let value = crate::states::choose(condition.clone(), yes.value, no.value, span)?;
        let mut inputs = vec![Input { name, condition }];
        inputs.extend(yes.inputs);
        inputs.extend(no.inputs);
        Ok(Self {
            candidates: yes.candidates,
            value,
            inputs,
        })
    }
}
#[derive(Debug, Clone)]
pub(crate) struct Pending {
    pub key: u64,
    pub choice: Choice,
    pub scope: Scope,
    pub locals: u16,
}
/// Bytecode and source choices belonging only to a development build.
#[derive(Debug, Clone)]
pub struct Selection {
    /// Node and style row packed into one identity.
    pub key: u64,
    /// Every declaration, including equal-valued competitors.
    pub candidates: Vec<Span>,
    /// Evaluated in the mounted node's committed lexical frames.
    pub winner: Code,
    /// Per-candidate admission, checked against a claimed winner at read time.
    pub guards: Vec<Code>,
    /// State name (none for a class condition), condition range and code.
    pub inputs: Vec<(Option<&'static str>, Span, Code)>,
}
impl Lowerer<'_> {
    pub(crate) fn selection_program(&mut self, plan: &Plan) -> Result<(), LowerError> {
        let Some(sites) = &mut self.sites else {
            return Ok(());
        };
        let pending = std::mem::take(&mut sites.pending);
        if pending.is_empty() {
            return Ok(());
        }
        self.b = PlanBuilder::from_plan(plan.clone());
        let mut out = vec![];
        for p in pending {
            let guard_span = self.root.span;
            let mut compile = |value: &Expr| {
                let mut a = Asm::new();
                let mut locals = p.locals;
                expr::compile(self, &mut a, value, &p.scope, &mut locals)?;
                Ok::<_, LowerError>(self.b.code(a))
            };
            let winner = compile(&p.choice.value)?;
            let guards = (0..p.choice.candidates.len())
                .map(|i| {
                    compile(&leaves(&p.choice.value, &|e| {
                        Expr::Bool(matches!(e,Expr::Number(n,_) if *n==i as f64), guard_span)
                    }))
                })
                .collect::<Result<_, LowerError>>()?;
            let inputs = p
                .choice
                .inputs
                .into_iter()
                .map(|i| Ok((i.name, i.condition.span(), compile(&i.condition)?)))
                .collect::<Result<_, LowerError>>()?;
            out.push(Selection {
                key: p.key,
                candidates: p.choice.candidates,
                winner,
                guards,
                inputs,
            });
        }
        let program = std::mem::take(&mut self.b)
            .finish()
            .map_err(|e| LowerError {
                id: "lower-selection",
                message: e.to_string(),
                span: self.root.span,
            })?;
        let sites = self.sites.as_mut().expect("mapped");
        sites.selections = out;
        sites.selection_program = Some(program);
        Ok(())
    }
}
