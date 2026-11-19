use crate::{
    census::Census,
    expr::{finite, Scope},
    lowering,
    plan::Plan,
    projection::styles,
    resource::quote,
};
use exact_kernel::{StyleId, StyleProps};
use exact_plan::{ArmsId, BindingKind, BindingsRow, Code, NodesId, Value};
use exact_runner::bridge;
use std::collections::BTreeSet;

pub(crate) type Tuples = BTreeSet<u32>;
type Pin = (Option<ArmsId>, Code);
type Lowered<T> = Result<T, String>;
type ResolvedStyle = (StyleProps, Vec<Box<str>>);

pub(crate) fn pin(b: &BindingsRow) -> bool {
    b.kind == BindingKind::Style && b.id == StyleId::Mode as u16
}

fn literal(plan: &Plan, code: Code) -> Option<String> {
    let body = lowering::lower(plan, code).ok()?;
    if let lowering::Expr::Text(pin) = body.value {
        return body.writes.is_empty().then_some(pin);
    }
    None
}

pub(crate) fn changing(plan: &Plan) -> bool {
    *plan.facts.changing_mode.get_or_init(|| {
        plan.bindings
            .iter()
            .any(|b| pin(&b) && literal(plan, b.expr).is_none())
    })
}

/// Walk plan parents, crossing an arm through its region's parent.
fn chain(plan: &Plan, site: NodesId) -> Vec<Pin> {
    let mut at = Some(site);
    let mut pins = Vec::new();
    while let Some(site) = at {
        let node = plan.node(site);
        let bindings = node.bindings.iter().map(|id| plan.binding(id));
        pins.extend(bindings.filter(pin).map(|b| (node.arm, b.expr)));
        let mut arm = node.arm;
        at = node.parent;
        while let (None, Some(id)) = (at, arm) {
            let region = plan.region(plan.arm(id).region);
            (at, arm) = (region.parent, region.arm);
        }
    }
    pins.reverse();
    pins
}

pub(crate) fn folded(plan: &Plan, site: NodesId) -> Option<u32> {
    let pins = chain(plan, site);
    pins.into_iter().try_fold(0, |base, (_, code)| {
        bridge::pinned(plan, &literal(plan, code)?, base)
    })
}

pub(crate) fn has_pin(plan: &Plan, site: NodesId) -> bool {
    let bindings = plan.node(site).bindings;
    bindings.iter().map(|id| plan.binding(id)).any(|b| pin(&b))
}

pub(crate) fn inputs(plan: &Plan, site: NodesId) -> impl Iterator<Item = Code> {
    has_pin(plan, site)
        .then(|| chain(plan, site))
        .into_iter()
        .flatten()
        .map(|(_, code)| code)
}

pub(crate) fn words(plan: &Plan, mut tuple: u32) -> Vec<String> {
    let mut words = Vec::new();
    for axis in plan.axes.iter().rev() {
        let values: Vec<_> = plan.str(axis.values).split('|').collect();
        let value = values[tuple as usize % values.len()];
        words.push(format!("{}={value}", plan.str(axis.name)));
        tuple /= values.len() as u32;
    }
    words.reverse();
    words
}

fn compose_at(
    plan: &Plan,
    scope: &Scope,
    pins: &[Pin],
    base: u32,
    tuples: &mut Tuples,
) -> Lowered<String> {
    let Some((&(owner, code), rest)) = pins.split_first() else {
        tuples.insert(base);
        return Ok(quote(&words(plan, base).join(" ")));
    };
    let invalid = || "mode pin needs a declared axis and value in every arm".to_owned();
    finite(plan, code, &scope.owner(plan, owner)?, &mut |value| {
        let next = bridge::pinned(plan, value.as_str().ok_or_else(invalid)?, base);
        let next = next.ok_or_else(invalid)?;
        compose_at(plan, scope, rest, next, tuples)
    })
}

pub(crate) fn compose(plan: &Plan, site: NodesId, scope: &Scope) -> Lowered<(String, Tuples)> {
    let mut tuples = Tuples::new();
    let js = compose_at(plan, scope, &chain(plan, site), 0, &mut tuples)?;
    Ok((js, tuples))
}

fn read(plan: &Plan, b: &BindingsRow, value: &Value, tuple: u32) -> Lowered<ResolvedStyle> {
    let mut style = StyleProps::default();
    let previous = bridge::set_tuple(tuple);
    let (result, names) = exact_kernel::style::theme::recorded(|| {
        let written = !bridge::unsets(b.id, value);
        written
            .then(|| bridge::set_binding_style(&mut style, b, value, plan))
            .transpose()
    });
    bridge::set_tuple(previous);
    result.map(|_| (style, names)).map_err(|e| format!("{e:?}"))
}

pub(crate) struct Declaration {
    pub text: String,
    pub root_height: bool,
    pub paired_shadow: bool,
}

pub(crate) fn leaf(
    plan: &Plan,
    b: &BindingsRow,
    value: &Value,
    tuples: &Tuples,
    census: &mut Census,
) -> Lowered<(Declaration, bool)> {
    let first_tuple = *tuples.first().expect("a style has a tuple");
    let (style, names) = read(plan, b, value, first_tuple)?;
    let id = StyleId::from_bit(b.id as u32).expect("validated style");
    let mut first = Declaration {
        text: styles::declaration(&style, id, plan)?,
        root_height: styles::root_value(&style),
        paired_shadow: styles::paired_shadow(&style),
    };
    let Some(name) = names.first().filter(|_| tuples.len() > 1) else {
        return Ok((first, !names.is_empty()));
    };
    let refuse = || {
        format!("style {} reads token {name:?} with different declaration shapes; give it one declaration shape in every tuple", id.name())
    };
    let shape = |s: &StyleProps| {
        (
            styles::root_value(s),
            styles::paired_shadow(s),
            s.box_shadow.shadows().len(),
        )
    };
    let mut arms = vec![(first_tuple, first.text.clone())];
    for &tuple in tuples.iter().skip(1) {
        let (other, _) = read(plan, b, value, tuple).map_err(|_| refuse())?;
        if shape(&style) != shape(&other) {
            return Err(refuse());
        }
        arms.push((
            tuple,
            styles::declaration(&other, id, plan).map_err(|_| refuse())?,
        ));
    }
    if arms.iter().all(|(_, css)| *css == first.text) {
        return Ok((first, true));
    }
    let token = plan
        .theme
        .iter()
        .position(|t| plan.str(t.name) == name.as_ref())
        .ok_or_else(refuse)?;
    let row = &plan.theme[token];
    let property = styles::css_name(id);
    let prefix = format!("{property}:");
    let keywords = ["inherit", "initial", "unset", "revert", "revert-layer"];
    let (mut axes, mut stride) = (Vec::new(), 1);
    let slice = |t: usize| plan.theme_slices[row.slices.start as usize + t].value;
    for (i, axis) in plan.axes.iter().enumerate().rev() {
        let count = plan.str(axis.values).split('|').count();
        if (0..row.slices.len as usize)
            .any(|t| t / stride % count + 1 < count && slice(t) != slice(t + stride))
        {
            axes.push(i);
        }
        stride *= count;
    }
    let var = format!("--e{token}");
    for (tuple, css) in arms {
        let css = css.strip_prefix(&prefix).ok_or_else(refuse)?;
        let value = css.strip_suffix(';').ok_or_else(refuse)?;
        if value.contains(';') || keywords.contains(&value) {
            return Err(refuse());
        }
        let words = words(plan, tuple);
        let selector: String = axes
            .iter()
            .rev()
            .map(|i| format!("[data-exact-mode~={}]", quote(&words[*i])))
            .collect();
        let rule = format!("{selector}{{{var}:{}}}", value.replace('<', "\\3c "));
        let old = census.mode_css.insert((selector, token), rule.clone());
        if old.is_some_and(|old| old != rule) {
            return Err(refuse());
        }
    }
    first.text = format!("{property}:var({var});");
    Ok((first, true))
}
