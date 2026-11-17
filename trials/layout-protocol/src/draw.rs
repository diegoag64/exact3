//! The screen catalogue and fixed draw, published before any sessions.
use crate::migration::apps;
use exact_kernel::{NodeType, StyleId};
use exact_plan::BindingKind;
use serde_json::{json, Value};
use std::{collections::BTreeMap, path::Path};

pub const SEED: u64 = 0x1177_020a;

pub fn catalogue(root: &Path) -> Result<Value, String> {
    let mut candidates = Vec::new();
    let mut excluded = Vec::new();
    for app in apps(&root.join("apps"))? {
        let name = app
            .strip_prefix(root)
            .map_err(|e| e.to_string())?
            .to_string_lossy()
            .to_string();
        // Nested entry apps belong to their containing app for the four-screen cap.
        let group = name.split('/').nth(1).unwrap().to_string();
        let p = match contract::compile_path(&app.join("app.contract")) {
            Ok(p) => p,
            Err(e) => {
                excluded.push(json!({"app":name,"reason":e.id}));
                continue;
            }
        };
        let roots: Vec<_> = p
            .nodes
            .iter()
            .filter(|n| n.parent.is_none() && n.arm.is_none())
            .collect();
        let fixed = roots.iter().all(|n| {
            [StyleId::Width, StyleId::Height].iter().all(|id| {
                n.bindings.iter().any(|i| {
                    let r = p.bindings.get(i.0 as usize).unwrap();
                    r.kind == BindingKind::Style
                        && r.id == *id as u16
                        && matches!(
                            contract_lower::layout_trial::literal(&p, r.expr),
                            Some(exact_plan::Value::Number(_))
                        )
                })
            })
        });
        if p.nodes.len() < 2 || roots.iter().all(|n| n.node_type == NodeType::Canvas as u8) || fixed
        {
            excluded.push(
                json!({"app":name,"reason":"canvas, no composed screen, or fixed-size roots"}),
            );
            continue;
        }
        let mut routes = Vec::new();
        for r in p.routes.iter().filter(|r| !r.notfound) {
            routes.push(p.str(r.pattern).to_string());
        }
        if routes.is_empty() {
            routes.push("/".into());
        }
        for route in routes {
            candidates.push(json!({"app":name,"group":group,"route":route}));
        }
    }
    candidates.sort_by_key(|v| format!("{}#{}", v["app"], v["route"]));
    let published = candidates.clone();
    let selected = select(candidates)?;
    Ok(
        json!({"seed":SEED,"generator":"xorshift64 (13,7,17); descending Fisher-Yates; remainder selects index",
        "rule":"all declared routes of composed app roots; exclude canvas-only, single-node and fixed-size roots; nested entries share their top-level app's cap; sorted app then route; at most four per app",
        "candidates":published,"excluded":excluded,"draw":selected}),
    )
}

fn select(mut candidates: Vec<Value>) -> Result<Vec<Value>, String> {
    let mut seed = SEED;
    for i in (1..candidates.len()).rev() {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        candidates.swap(i, seed as usize % (i + 1));
    }
    let mut selected = Vec::new();
    let mut counts = BTreeMap::<String, usize>::new();
    for c in candidates {
        let count = counts
            .entry(c["group"].as_str().unwrap().into())
            .or_default();
        if *count == 4 {
            continue;
        }
        *count += 1;
        selected.push(c);
        if selected.len() == 12 {
            break;
        }
    }
    if selected.len() != 12 {
        return Err(format!("only {} eligible screens", selected.len()));
    }
    Ok(selected)
}

/// Reproduce the published candidate pool; later app changes cannot redraw it.
pub fn draw(root: &Path) -> Result<Value, String> {
    let mut published: Value = serde_json::from_str(
        &std::fs::read_to_string(root.join("trials/layout-protocol/draw.json"))
            .map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    if published["seed"] != SEED {
        return Err("the published draw seed changed".into());
    }
    let candidates = published["candidates"]
        .as_array()
        .ok_or("candidate pool is absent")?
        .clone();
    published["draw"] = serde_json::to_value(select(candidates)?).map_err(|e| e.to_string())?;
    Ok(published)
}
