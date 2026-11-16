//! The tree's `svg` sites: every app entry compiled, every vector node and
//! binding counted as static or bound to state, and what the lowering refuses.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use exact_kernel::{NodeType, PropId, StyleId};
use exact_plan::{BindingKind, NodesId, Opcode};
use serde_json::{json, Value};

fn entries(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(read) = std::fs::read_dir(dir) else { return };
    let mut paths: Vec<PathBuf> = read.flatten().map(|e| e.path()).collect();
    paths.sort();
    if paths.iter().any(|p| p.file_name().is_some_and(|n| n == "app.json")) && dir.join("app.contract").exists() {
        out.push(dir.to_path_buf());
    }
    for p in paths {
        if p.is_dir() && !p.ends_with("target") && !p.ends_with("node_modules") {
            entries(&p, out);
        }
    }
}

fn constant(plan: &exact_plan::Plan, code: exact_plan::Code) -> bool {
    let code = plan.read_code(plan.code(code)).0;
    let ret = Opcode::Return as u8;
    matches!(code, [op, .., r] if *r == ret && (*op == Opcode::Number as u8 && code.len() == 10
        || *op == Opcode::Str as u8 && code.len() == 6 || *op == Opcode::Bool as u8 && code.len() == 3))
}

/// Count every app entry under `apps`.
pub fn run(apps: &Path) -> Result<Value, String> {
    let mut dirs = vec![];
    entries(apps, &mut dirs);
    let mut kinds: BTreeMap<String, u32> = BTreeMap::new();
    let mut fields: BTreeMap<String, (u32, u32)> = BTreeMap::new();
    let (mut compiled, mut failed, mut lowered, mut refused) = (0, vec![], 0, vec![]);
    for dir in &dirs {
        let plan = match contract::compile_path(&dir.join("app.contract")) {
            Ok(p) => p,
            Err(e) => {
                failed.push(json!({"app": dir, "error": e.message}));
                continue;
            }
        };
        compiled += 1;
        for i in 0..plan.nodes.len() as u32 {
            let node = plan.node(NodesId(i));
            let Some(ty) = NodeType::from_wire(node.node_type) else { continue };
            if ty != NodeType::Svg && !ty.is_svg_element() {
                continue;
            }
            *kinds.entry(ty.svg_tag().unwrap_or("?").to_string()).or_default() += 1;
            for b in node.bindings.iter() {
                let b = plan.binding(b);
                let name = match b.kind {
                    BindingKind::Prop => format!("{:?}", PropId::from_wire(b.id)),
                    BindingKind::Style => format!("{:?}", StyleId::from_bit(b.id as u32)),
                };
                let e = fields.entry(name).or_default();
                if constant(&plan, b.expr) {
                    e.0 += 1;
                } else {
                    e.1 += 1;
                }
            }
        }
        let (l, r) = crate::lower::lower_plan(&plan, None);
        lowered += l.len();
        refused.extend(r.into_iter().map(|r| json!({"app": dir, "refusal": r})));
    }
    Ok(json!({
        "entries": dirs.len(), "compiled": compiled, "failed": failed,
        "nodes": kinds,
        "bindings": fields.into_iter().map(|(k, (s, d))| (k, json!({"static": s, "bound": d}))).collect::<BTreeMap<_, _>>(),
        "lowered": lowered, "refused": refused,
    }))
}
