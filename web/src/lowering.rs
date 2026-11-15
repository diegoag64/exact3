//! Plan expressions lower to the closed literal, variable and call form (LLP 1177.009).
use exact_plan::{bytes::Reader, Code, Opcode, Plan, Stdlib};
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

    pub fn js(&self) -> String {
        match self {
            Self::Number(n) => n.to_string(),
            Self::Text(s) => serde_json::to_string(s).unwrap().replace('<', "\\u003c"),
            Self::Slot(id) => format!("s{id}"),
            Self::Input => "e.target.value".into(),
            Self::Unit => "undefined".into(),
            Self::Call("text", args) => format!("String({})", args[0].js()),
            Self::Call(op, args) => format!("({}{}{})", args[0].js(), op, args[1].js()),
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
            Opcode::Add | Opcode::Concat => {
                let right = pop(&mut stack)?;
                Expr::Call("+", vec![pop(&mut stack)?, right])
            }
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
