//! Document viewport declarations and their shape projections.

use super::{platform, topology, value, viewport_size, Checked, Plan};
use exact_plan::TypeKind;
use exact_runner::viewport_reads::Reads;

// The data bake may stamp host answers as initial values and store readers.
// Publish the viewport declarations the compiler supplied, then settle them
// on the document's own runner before painting and on its carrier at activation.
pub(crate) fn preserve_viewport_rows<T, E>(
    plan: &mut exact_plan::Plan,
    specialize: impl FnOnce(&mut exact_plan::Plan) -> Result<T, E>,
) -> Result<T, E> {
    let declarations: std::collections::BTreeMap<_, _> = plan
        .resources
        .iter()
        .filter(|row| plan.str(row.source) == exact_runner::viewport::SOURCE)
        .map(|row| (row.name, (row.initial, row.initial_args, row.reader)))
        .collect();
    let result = specialize(plan)?;
    if declarations.is_empty() {
        return Ok(result);
    }
    for row in &mut plan.resources {
        if let Some(&(initial, args, reader)) = declarations.get(&row.name) {
            (row.initial, row.initial_args, row.reader) = (initial, args, reader);
        }
    }
    Ok(result)
}

pub(super) fn shared_viewport(plan: &Plan) -> bool {
    plan.resources
        .iter()
        .filter(|row| platform(plan, row))
        .nth(1)
        .is_some()
}

pub(super) fn viewport_sample(name: &str) -> Option<String> {
    if let Some(field) = topology::Field::named(name) {
        Some(field.read())
    } else if name == "pointer" {
        Some("platformPointerValue()".into())
    } else {
        viewport_size(name).map(str::to_owned)
    }
}

fn declaration_reads(plan: &Plan, row: &exact_plan::ResourcesRow) -> Reads {
    let Some(field) = plan.type_(row.ty).fields.iter().next() else {
        return Reads::default();
    };
    // Keep resource ids and executable bodies. The reader recognizes viewport
    // rows by source name, so it can classify this declaration in isolation.
    let mut isolated = (**plan).clone();
    for other in &mut isolated.resources {
        if other.name != row.name && platform(plan, other) {
            other.source = plan.field(field).name;
        }
    }
    Reads::of(&isolated)
}

pub(crate) fn platform_row(plan: &Plan, row: &exact_plan::ResourcesRow) -> Checked<String> {
    for (invalid, message) in [
        (!row.args.is_empty(), "exactViewport takes no arguments. Call exactViewport() without arguments"),
        (row.keep, "exactViewport cannot use keep. Remove keep to read the current document"),
        (row.reader, "exactViewport cannot use a store reader. Declare a resource answered by exactViewport()"),
        (row.initial.len != 0, "exactViewport cannot use an initial value. Remove it to let the document answer"),
        (row.placeholder.is_some() || row.placeholder_value.len != 0, "exactViewport cannot use a placeholder. Remove the else clause"),
        (!row.each.is_empty(), "exactViewport cannot be a request family. Declare it inside the component mounted by the keyed view"),
    ] {
        if invalid {
            return Err(message.into());
        }
    }
    if plan.type_(row.ty).kind != TypeKind::Record {
        return Err("exactViewport answers a record; declare a shape with the fields read".into());
    }
    let mut values = Vec::new();
    let mut names = Vec::new();
    let shared = shared_viewport(plan);
    let reads = if shared {
        declaration_reads(plan, row)
    } else {
        Reads::of(plan)
    };
    let baked = exact_runner::viewport::Viewport::default();
    for f in plan.type_(row.ty).fields.iter() {
        let name = plan.str(plan.field(f).name);
        let sample = viewport_sample(name).ok_or_else(|| {
            format!("viewport.{name} is not provided on the web yet; use width, height or pointer")
        })?;
        let default = || value(&baked.field(name).expect("admitted viewport fact"));
        let read = if shared && reads.reads(name) {
            format!("platformFacts?platformFacts.{name}:{}", default()?)
        } else if !shared && name == "pointer" && !reads.reads(name) {
            "'fine'".into()
        } else if !reads.reads(name) && (shared || viewport_size(name).is_none()) {
            default()?
        } else {
            sample
        };
        values.push(read);
        names.push(name);
    }
    let mut keys = Vec::new();
    for (index, name) in names.iter().enumerate().filter(|(_, n)| reads.reads(n)) {
        let input = format!("v[{index}]");
        if topology::Field::named(name).is_some() {
            if let Some(comparisons) = reads.comparisons_for(name) {
                for comparison in comparisons {
                    keys.push(topology::viewport_comparison(
                        comparison.op,
                        &comparison.constant,
                        &input,
                    )?);
                }
            } else {
                keys.push(input);
            }
        } else if let Some(media) = reads.media_for(name) {
            for m in media {
                keys.push(topology::viewport_comparison(m.op, &m.constant, &input)?);
            }
        } else {
            keys.push(input);
        }
    }
    let gate = row
        .gate
        .iter()
        .map(|a| crate::resource::expr(plan, plan.arg(a).expr))
        .collect::<Checked<Vec<_>>>()?;
    let gate = gate.first().map(String::as_str).unwrap_or("true");
    let body = values.join(",");
    let key = keys.join(",");
    let key = if plan.facts.development {
        format!("($work.viewportKeys=($work.viewportKeys||0)+1,JSON.stringify([{key}]))")
    } else {
        format!("JSON.stringify([{key}])")
    };
    let (initial, enabled) =
        if let Some((baked, enabled)) = plan.facts.viewport_bake.get(&row.name.0) {
            (value(baked)?, *enabled)
        } else {
            let values = names
                .iter()
                .map(|name| value(&baked.field(name).expect("admitted size")))
                .collect::<Checked<Vec<_>>>()?;
            (format!("[{}]", values.join(",")), true)
        };
    let fields = names
        .iter()
        .enumerate()
        .filter_map(|(i, name)| topology::Field::named(name).map(|field| (i, field)))
        .collect::<Vec<_>>();
    let value_valid = if !fields.is_empty() {
        let valid = fields.iter().fold(
            "Number.isInteger(n)&&n>=0".to_owned(),
            |tail, (i, field)| format!("i==={i}?{}:{tail}", field.valid("n")),
        );
        let valid = if let Some(i) = names.iter().position(|name| *name == "pointer") {
            format!("i==={i}?n==='fine'||n==='coarse'||n==='none':{valid}")
        } else {
            valid
        };
        format!("v.every((n,i)=>{valid})")
    } else if let Some(index) = names.iter().position(|name| *name == "pointer") {
        format!(
            "v.every((n,i)=>i==={index}?n==='fine'||n==='coarse'||n==='none':Number.isInteger(n)&&n>=0)"
        )
    } else {
        "v.every(n=>Number.isInteger(n)&&n>=0)".into()
    };
    let validation = format!(
        "Array.isArray(v)&&v.length==={}&&{value_valid}",
        names.len()
    );
    Ok(format!(
        "{{platform:{{read:()=>[{body}],key:v=>{key},valid:v=>{validation}}},value:{initial},enabled:{enabled},pending:false,failed:false,failure:null,active:null,gate:()=>{gate}}}"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use exact_plan::{ResourcesId, ResourcesRow};

    fn compiled() -> exact_plan::Plan {
        contract::compile("shape Viewport\n  width: number\ncomponent App\n  resource viewport = exactViewport() as shape Viewport\n  view\n    text `${viewport.width}`\n").unwrap()
    }

    #[test]
    fn viewport_refusals_name_the_condition_and_its_fix() {
        let compiled = compiled();
        let cases: [(fn(&mut ResourcesRow), &str, &str); 7] = [
            (|r| r.args.len = 1, "arguments", "Call exactViewport()"),
            (|r| r.keep = true, "keep", "Remove keep"),
            (
                |r| r.reader = true,
                "store reader",
                "answered by exactViewport()",
            ),
            (
                |r| r.initial.len = 1,
                "initial value",
                "let the document answer",
            ),
            (
                |r| r.placeholder = Some(ResourcesId(0)),
                "placeholder",
                "Remove the else clause",
            ),
            (
                |r| r.placeholder_value.len = 1,
                "placeholder",
                "Remove the else clause",
            ),
            (|r| r.each.len = 1, "request family", "inside the component"),
        ];
        for development in [false, true] {
            let mut plan = Plan::new(&compiled);
            plan.facts.development = development;
            platform_row(&plan, &plan.resources[0]).unwrap();
            for (mutate, condition, fix) in cases {
                let mut row = plan.resources[0].clone();
                mutate(&mut row);
                let reason = platform_row(&plan, &row).unwrap_err();
                assert!(
                    reason.contains(condition) && reason.contains(fix),
                    "{reason}"
                );
            }
        }
    }

    #[test]
    fn data_bake_cannot_turn_a_viewport_declaration_into_a_store_reader() {
        let mut plan = compiled();
        let before = plan.resources[0].clone();
        let mut baked = contract::bake(plan.clone(), ()).unwrap();
        assert_ne!(baked.resources[0].initial, before.initial);
        baked.resources[0].reader = true;
        assert!(platform_row(&Plan::new(&baked), &baked.resources[0]).is_err());
        preserve_viewport_rows(&mut plan, |plan| {
            *plan = baked;
            Ok::<_, ()>(())
        })
        .unwrap();
        assert_eq!(plan.resources[0], before);
        platform_row(&Plan::new(&plan), &plan.resources[0]).unwrap();
    }
}
