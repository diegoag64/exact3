//! Closed style alternatives are parsed before mount. Settlement selects the retained
//! declaration by its evaluated number or string and never parses CSS.
use crate::code::closed_values;
use exact_core::{
    style_ir::{StyleOperand, StyleValue},
    CoreFault, SlotId, Turn,
};
use exact_plan::{BindingsRow, Plan, Value};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Declaration {
    Set(StyleValue),
    Clear,
    EmptyShadow,
    PlaceholderColour([u32; 2]),
    Invalid(String),
}

pub type StyleLink = fn(&Plan, &BindingsRow, &Value) -> Option<Declaration>;

/// The generated product supplies the parser's answers for its own wire rows. Only
/// a product with a dynamic declaration takes the evaluator for a bound style.
#[derive(Clone, Copy)]
pub struct StyleUnit {
    pub parse: StyleLink,
    pub bind: Option<fn(&Plan, &BindingsRow, StyleLink) -> Option<Box<dyn BoundStyle>>>,
}
impl StyleUnit {
    pub(crate) fn prepare(self, p: &Plan, b: &BindingsRow) -> Option<Box<dyn BoundStyle>> {
        self.bind?(p, b, self.parse)
    }
}
pub trait BoundStyle {
    fn publish(
        &self,
        turn: &mut Turn<'_>,
        site: SlotId,
        field: exact_core::scene_delta::Field,
        value: &Value,
        journal: &mut Vec<String>,
        view: u32,
    ) -> Result<(), CoreFault>;
}
pub fn bind_style(p: &Plan, b: &BindingsRow, parse: StyleLink) -> Option<Box<dyn BoundStyle>> {
    Some(Box::new(alternatives(p, b, parse)?))
}

#[derive(Default)]
pub(crate) struct Alternatives {
    numbers: BTreeMap<u64, Declaration>,
    strings: BTreeMap<String, Declaration>,
}

impl BoundStyle for Alternatives {
    fn publish(
        &self,
        turn: &mut Turn<'_>,
        site: SlotId,
        field: crate::support::Field,
        value: &Value,
        journal: &mut Vec<String>,
        view: u32,
    ) -> Result<(), CoreFault> {
        let crate::support::Field::Style(property, written) = field else {
            return Err(CoreFault::InvalidPlan);
        };
        let declaration = match value {
            Value::Number(n) => self.numbers.get(&n.to_bits()),
            v => v.as_str().and_then(|s| self.strings.get(s)),
        }
        .ok_or(CoreFault::InvalidPlan)?;
        let operand = match declaration {
            Declaration::Set(v) => Some(StyleOperand::binding(*v, written)),
            Declaration::Clear => None,
            Declaration::PlaceholderColour(_) | Declaration::EmptyShadow => {
                return Err(CoreFault::InvalidPlan)
            }
            Declaration::Invalid(detail) => {
                journal.push(format!("view {view}: {detail}"));
                None
            }
        };
        turn.set_style_value(site, property, operand)
    }
}

pub(crate) fn alternatives(p: &Plan, b: &BindingsRow, parse: StyleLink) -> Option<Alternatives> {
    if !p.theme.is_empty() {
        return None;
    }
    let mut out = Alternatives::default();
    closed_values(p, b, |v: Value| {
        let d = parse(p, b, &v)?;
        // A repeated tree may allocate intervening view identities.
        if matches!(d, Declaration::Invalid(_)) && !p.regions.is_empty() {
            return None;
        }
        match v {
            Value::Number(n) => out.numbers.insert(n.to_bits(), d),
            s => out.strings.insert(s.as_str()?.to_owned(), d),
        };
        Some(())
    })?;
    Some(out)
}

/// Each closed alternative of a computed style binding and its parsed declaration, in
/// the order the generated link lists them; `None` when the domain is open.
pub fn forms(p: &Plan, b: &BindingsRow, parse: StyleLink) -> Option<Vec<(Value, Declaration)>> {
    let a = alternatives(p, b, parse)?;
    let numbers = a
        .numbers
        .into_iter()
        .map(|(n, d)| (Value::Number(f64::from_bits(n)), d));
    Some(
        numbers
            .chain(a.strings.into_iter().map(|(s, d)| (Value::str(&s), d)))
            .collect(),
    )
}

/// The display keywords the plan's display bindings name: a literal's, and each closed
/// alternative of a computed one. `None` where a binding's domain is open, so that any
/// keyword may arrive and a product links every solver. A measured leaf's display names
/// no solver: a text, field or native button is laid out as a leaf whatever it says.
pub fn display_forms(p: &Plan) -> Option<std::collections::BTreeSet<String>> {
    let mut forms = std::collections::BTreeSet::new();
    let display = exact_kernel::StyleId::Display as u16;
    let leaf = |kind: exact_core::layout_seam::LayoutKind| {
        kind.is_text() || kind == exact_core::layout_seam::LayoutKind::Button
    };
    let boxes = p
        .nodes
        .iter()
        .filter(|n| !crate::regions::layout_kind(p, n).is_some_and(leaf));
    for b in boxes.flat_map(|n| n.bindings.iter().map(|id| p.binding(id))) {
        if b.kind != exact_plan::BindingKind::Style || b.id != display {
            continue;
        }
        match crate::direct(p.code(b.expr), exact_plan::Opcode::Str) {
            Some(id) => {
                forms.insert(p.str(exact_plan::StrId(id)).to_owned());
            }
            None => closed_values(p, &b, |v| {
                forms.insert(v.as_str()?.to_owned());
                Some(())
            })?,
        }
    }
    Some(forms)
}
