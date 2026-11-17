use std::{collections::BTreeSet, path::Path};

use crate::plan::Plan;
use exact_diag::Diagnostic;
use exact_plan::{bytes::Reader, Code, Opcode, Operand, Stdlib};

use crate::{
    diagnostic::{refusal, STATIC},
    provenance,
};

pub(crate) fn admit(
    plan: &Plan,
    map: &contract::SourceMap,
    app: &Path,
    query_snapshot: bool,
) -> Result<(), Box<Diagnostic>> {
    for (site, node) in plan.nodes.iter().enumerate() {
        for binding in node.bindings.iter() {
            if let Some(input) = reads(plan, plan.binding(binding).expr, query_snapshot) {
                return Err(reject(input, Some(site), map, app).into());
            }
        }
    }
    for (index, region) in plan.regions.iter().enumerate() {
        for code in [region.subject, region.key] {
            if let Some(input) = reads(plan, code, query_snapshot) {
                let dependent = plan.nodes.iter().position(|node| {
                    node.arm
                        .is_some_and(|arm| plan.arms[arm.0 as usize].region.0 as usize == index)
                });
                return Err(reject(input, dependent, map, app).into());
            }
        }
    }
    Ok(())
}

fn reject(input: &str, site: Option<usize>, map: &contract::SourceMap, app: &Path) -> Diagnostic {
    let owner = site.map_or_else(|| "A region".into(), |site| format!("Node {site}"));
    let mut d = refusal(
        STATIC,
        format!("{owner} needs URL {input} binding lowering"),
        "Remove the URL-dependent binding, or use an emitter with query and fragment lowering",
    );
    if let Some(site) = site {
        match provenance::range(map, site, app) {
            Ok(range) => d.range = Some(range),
            Err(e) => d.message.push_str(&format!("; {e}")),
        }
    }
    d
}

pub(crate) fn reads(plan: &Plan, code: Code, query_snapshot: bool) -> Option<&'static str> {
    let mut pending = vec![code];
    let mut visited = BTreeSet::new();
    let location_fields: BTreeSet<_> = plan
        .types
        .iter()
        .filter(|ty| plan.str(ty.name) == "Entry")
        .flat_map(|ty| ty.fields.iter().enumerate())
        .filter(|(_, field)| {
            matches!(plan.str(plan.fields[field.0 as usize].name), "fragment")
                || (!query_snapshot && plan.str(plan.fields[field.0 as usize].name) == "url")
        })
        .map(|(index, _)| index as u16)
        .collect();
    let mut location_field = false;
    while let Some(code) = pending.pop() {
        if !visited.insert((code.offset, code.len)) {
            continue;
        }
        let mut reader = Reader::new(plan.code(code));
        // The compiler validates code; operand boundaries come from the plan table.
        while !reader.is_empty() {
            let op =
                Opcode::from_wire(reader.u8().expect("Validated opcode")).expect("Known opcode");
            for operand in op.operands() {
                match operand {
                    Operand::U8 | Operand::Enum(_) => {
                        let value = reader.u8().expect("Validated byte operand");
                        if op == Opcode::Call {
                            match Stdlib::from_wire(value) {
                                Some(Stdlib::SearchParam) if !query_snapshot => {
                                    return Some("query")
                                }
                                Some(Stdlib::Fragment) => return Some("fragment"),
                                _ => {}
                            }
                        }
                    }
                    Operand::U16 => {
                        let value = reader.u16().expect("Validated short operand");
                        location_field |= op == Opcode::Field && location_fields.contains(&value);
                    }
                    Operand::F64 => {
                        reader.f64().expect("Validated number operand");
                    }
                    Operand::U32 | Operand::Str | Operand::Idx(_) => {
                        let value = reader.u32().expect("Validated index operand");
                        if op == Opcode::LoadDerive {
                            pending.push(plan.derives[value as usize].body);
                        }
                    }
                }
            }
        }
    }
    // Field operands carry positions rather than record identities. In a routed
    // plan, these positions may expose URL inputs through an alias or list item.
    (plan.router.is_some() && location_field).then_some("query or fragment")
}

pub(crate) fn needed(plan: &Plan) -> bool {
    plan.bindings
        .iter()
        .any(|b| reads(plan, b.expr, false).is_some())
        || plan.regions.iter().any(|r| {
            [r.subject, r.key]
                .into_iter()
                .any(|c| reads(plan, c, false).is_some())
        })
}
