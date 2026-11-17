//! Every admitted tag, plus the contexts in which platform starts appear.
use crate::{apply, boot, Arm};
use exact_kernel::{AxisOffer, Frame, Kernel, NodeType, Offer, PropId, StyleId};
use exact_plan::{builder::PlanBuilder, BindingKind, BindingsRow, Plan, Value};

pub fn frames(k: &mut Kernel, width: f32) -> Result<Vec<(u32, Frame)>, String> {
    for id in k.roots().to_vec() {
        k.compute_layout(
            id,
            Offer {
                width: AxisOffer::Definite(width),
                height: AxisOffer::Definite(844.),
            },
        )
        .map_err(|e| format!("{e:?}"))?;
    }
    Ok(k.arena()
        .iter_live()
        .map(|s| (k.arena().local_id(s), k.arena().frame(s)))
        .collect())
}

pub fn bare(name: &str) -> Plan {
    let t = contract_lower::tags::tag(name).unwrap();
    let mut b = PlanBuilder::new(
        exact_kernel::SCHEMA_DIGEST,
        contract_lower::compiler_identity(),
    );
    let mut binding = |kind, id, value| BindingsRow {
        kind,
        id,
        expr: b.constant(&value),
        written: false,
    };
    let root = [
        binding(
            BindingKind::Style,
            StyleId::Display as u16,
            Value::str("flex"),
        ),
        binding(
            BindingKind::Style,
            StyleId::Width as u16,
            Value::Number(320.),
        ),
        binding(
            BindingKind::Style,
            StyleId::Height as u16,
            Value::Number(8.),
        ),
    ];
    let root = b.node(NodeType::View as u8, None, None, 0, &root, &[], None);
    let root = if t.node_type.is_svg_element() {
        b.node(NodeType::Svg as u8, Some(root), None, 0, &[], &[], None)
    } else {
        root
    };
    let mut rows = Vec::new();
    for (id, v) in t.fixed_styles {
        rows.push(BindingsRow {
            kind: BindingKind::Style,
            id: *id as u16,
            expr: b.constant(
                &v.parse::<f64>()
                    .map(Value::Number)
                    .unwrap_or_else(|_| Value::str(v)),
            ),
            written: false,
        });
    }
    for (id, v) in t.fixed_props {
        rows.push(BindingsRow {
            kind: BindingKind::Prop,
            id: *id as u16,
            expr: b.constant(&Value::str(v)),
            written: false,
        });
    }
    b.node(t.node_type as u8, Some(root), None, 0, &rows, &[], None);
    b.finish().unwrap()
}

pub fn compare(plan: Plan, seed: bool) -> Result<(usize, Vec<String>), String> {
    let c = apply(plan.clone(), Arm::C)?;
    let d = apply(plan, Arm::D)?;
    let mut c = boot(c, "/", 320.)?;
    let mut d = boot(d, "/", 320.)?;
    let mut protected = Vec::new();
    for slot in c.arena().iter_live() {
        let a = c.arena();
        let rows = a.layout_trial_platform_rows(slot);
        if [StyleId::MinWidth, StyleId::MinHeight, StyleId::BoxSizing]
            .iter()
            .any(|r| rows.has(*r))
        {
            protected.push(a.local_id(slot));
        }
    }
    for k in [&mut c, &mut d] {
        let ids: Vec<_> = k
            .arena()
            .iter_live()
            .filter_map(|s| {
                let a = k.arena();
                let role = a.props(s).str(PropId::AccessibilityRole);
                (a.node_type(s).is_replaced()
                    || matches!(a.node_type(s), NodeType::Control | NodeType::NativeView)
                    || matches!(role, Some("tablist" | "radiogroup")))
                .then_some(a.local_id(s))
            })
            .collect();
        for id in ids {
            k.set_intrinsic_size(id, Some((80., 44.)))
                .map_err(|e| format!("{e:?}"))?;
        }
    }
    // A real reset row removes the host's projected floor, through the same
    // layout and comparison path as the unseeded plan.
    if seed {
        let a = d.arena();
        let id = a
            .iter_live()
            .find(|&s| a.props(s).str(PropId::AccessibilityRole) == Some("tablist"))
            .map(|s| a.local_id(s))
            .ok_or("seed needs a tablist")?;
        let mut patch = exact_kernel::StyleProps::default();
        patch
            .set_dynamic(StyleId::MinHeight, &exact_kernel::StyleValue::Number(0.))
            .unwrap();
        d.apply(
            0,
            1,
            &[exact_kernel::Op::SetStyle {
                id,
                patch: Box::new(patch),
            }],
        )
        .map_err(|e| format!("{e:?}"))?;
    }
    let cf = frames(&mut c, 320.)?;
    let df = frames(&mut d, 320.)?;
    let differences = protected
        .iter()
        .filter_map(|id| {
            let c = cf.iter().find(|f| f.0 == *id)?.1;
            let d = df.iter().find(|f| f.0 == *id)?.1;
            (c != d).then(|| format!("node {id}: {c:?} != {d:?}"))
        })
        .collect();
    Ok((protected.len(), differences))
}

pub const CONTEXTS: &[(&str, &str)] = &[
    ("projected tabs", "column height=8\n      row role=\"tablist\"\n        button role=\"tab\" aria-controls=\"panel\"\n          text \"Tab\"\n      view id=\"panel\" role=\"tabpanel\""),
    ("projected radios", "row role=\"radiogroup\"\n      button role=\"radio\" aria-checked=true\n        text \"One\"\n      button role=\"radio\" aria-checked=false\n        text \"Two\""),
    ("route header and title", "column navigationKey=\"root\"\n      header\n        h1 \"Title\"\n        button\n          text \"Done\""),
    ("fields", "column\n      input aria-label=\"Name\"\n      textarea aria-label=\"Notes\"\n      select aria-label=\"Choice\"\n        option \"One\""),
    ("nested route", "main\n      for key in [\"route\"] key=key\n        if key == \"route\"\n          column navigationKey=key\n            header\n              h1 \"Title\""),

];

pub fn run() -> serde_json::Value {
    let mut failures = Vec::new();
    let mut tags = 0;
    let mut starts = 0;
    for (name, _) in contract_lower::vocab::tags() {
        tags += 1;
        match compare(bare(name), false) {
            Ok((n, differences)) => {
                starts += n;
                failures.extend(differences.into_iter().map(|d| format!("{name}: {d}")));
            }
            Err(e) => failures.push(format!("{name}: {e}")),
        }
    }
    for (name, src) in CONTEXTS {
        match contract::compile(&format!("component A\n  view\n    {src}\n"))
            .map_err(|e| format!("{e:?}"))
            .and_then(|p| compare(p, false))
        {
            Ok((n, differences)) => {
                starts += n;
                failures.extend(differences.into_iter().map(|d| format!("{name}: {d}")));
            }
            Err(e) => failures.push(format!("{name}: {e}")),
        }
    }
    serde_json::json!({"tags":tags,"contexts":CONTEXTS.len(),"protected_nodes":starts,"failures":failures})
}
