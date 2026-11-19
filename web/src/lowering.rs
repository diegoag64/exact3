//! Plan expressions lower to the closed literal, variable and call form (LLP 1177.009).
use crate::plan::Plan;
use exact_plan::{bytes::Reader, Code, Opcode, Stdlib};
use std::collections::BTreeSet;

#[derive(Clone)]
pub(crate) enum Expr {
    Number(f64),
    Text(String),
    Slot(u32),
    Call(&'static str, Vec<Expr>),
    Input,
    Unit,
}

impl Expr {
    pub fn slots(&self, into: &mut BTreeSet<u32>) {
        match self {
            Self::Slot(id) => {
                into.insert(*id);
            }
            Self::Call(_, args) => args.iter().for_each(|e| e.slots(into)),
            _ => {}
        }
    }

    pub fn arithmetic(&self) -> bool {
        match self {
            Self::Call(op, args) => {
                matches!(*op, "+" | "-" | "*" | "/" | "%") || args.iter().any(Self::arithmetic)
            }
            _ => false,
        }
    }
    pub fn js(&self) -> String {
        self.js_at(&BTreeSet::new())
    }
    pub fn js_at(&self, proposed: &BTreeSet<u32>) -> String {
        let js = |e: &Self| e.js_at(proposed);
        match self {
            Self::Number(n) => n.to_string(),
            Self::Text(s) => serde_json::to_string(s).unwrap().replace('<', "\\u003c"),
            Self::Slot(id) => format!("{}{id}", if proposed.contains(id) { "v" } else { "s" }),
            Self::Input => crate::control_emission::PAYLOAD.into(),
            Self::Unit => "undefined".into(),
            Self::Call("neg", args) => format!("(-{})", js(&args[0])),
            Self::Call("text", args) => format!("String({})", js(&args[0])),
            Self::Call(op, args) => format!("({}{}{})", js(&args[0]), op, js(&args[1])),
        }
    }
}

pub(crate) struct Body {
    pub value: Expr,
    pub writes: Vec<(u32, Expr)>,
}

pub(crate) fn lower(plan: &Plan, code: Code) -> Result<Body, String> {
    parameters(plan, code, &[])
}

pub(crate) fn parameters(plan: &Plan, code: Code, args: &[Expr]) -> Result<Body, String> {
    lower_at(plan, code, args, 0)
}

fn lower_at(plan: &Plan, code: Code, args: &[Expr], depth: usize) -> Result<Body, String> {
    if depth > 32 {
        return Err("derive depth above 32".into());
    }
    let mut reader = Reader::new(plan.code(code));
    let mut stack = Vec::new();
    let mut writes = Vec::new();
    let pop = |s: &mut Vec<Expr>| {
        s.pop()
            .ok_or_else(|| "expression stack underflow".to_string())
    };
    while !reader.is_empty() {
        let op = Opcode::from_wire(reader.u8().map_err(|e| format!("{e:?}"))?)
            .ok_or("unknown opcode")?;
        let expression = match op {
            Opcode::Number => {
                let n = reader.f64().map_err(|e| format!("{e:?}"))?;
                if !n.is_finite() {
                    return Err("nonfinite literal".into());
                }
                Expr::Number(n)
            }
            Opcode::Str => Expr::Text(plan.str(exact_plan::StrId(reader.u32().unwrap())).into()),
            Opcode::Unit => Expr::Unit,
            Opcode::LoadSlot => {
                let id = reader.u32().unwrap();
                let slot = &plan.slots[id as usize];
                if !matches!(
                    plan.types[slot.ty.0 as usize].kind,
                    exact_plan::TypeKind::Number | exact_plan::TypeKind::String
                ) || slot.persist
                {
                    return Err("non-scalar or persisted active state".into());
                }
                Expr::Slot(id)
            }
            Opcode::LoadParam => args
                .get(reader.u16().unwrap() as usize)
                .cloned()
                .ok_or("unbound action parameter")?,
            Opcode::LoadDerive => {
                let id = reader.u32().unwrap();
                let body = lower_at(plan, plan.derives[id as usize].body, args, depth + 1)?;
                if !body.writes.is_empty() {
                    return Err("derive writes state".into());
                }
                body.value
            }
            Opcode::Add
            | Opcode::Concat
            | Opcode::Sub
            | Opcode::Mul
            | Opcode::Div
            | Opcode::Rem => {
                let right = pop(&mut stack)?;
                let op = match op {
                    Opcode::Sub => "-",
                    Opcode::Mul => "*",
                    Opcode::Div => "/",
                    Opcode::Rem => "%",
                    _ => "+",
                };
                Expr::Call(op, vec![pop(&mut stack)?, right])
            }
            Opcode::Neg => Expr::Call("neg", vec![pop(&mut stack)?]),
            Opcode::Call if Stdlib::from_wire(reader.u8().unwrap()) == Some(Stdlib::ToString) => {
                Expr::Call("text", vec![pop(&mut stack)?])
            }
            Opcode::StoreSlot => {
                writes.push((reader.u32().unwrap(), pop(&mut stack)?));
                continue;
            }
            Opcode::Return if reader.is_empty() => break,
            _ => return Err(format!("{op:?} lowering")),
        };
        stack.push(expression);
    }
    if stack.is_empty() && !writes.is_empty() {
        stack.push(Expr::Unit);
    }
    if stack.len() != 1 {
        return Err("one expression result required".into());
    }
    Ok(Body {
        value: stack.pop().unwrap(),
        writes,
    })
}
