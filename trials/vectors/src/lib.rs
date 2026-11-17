//! The vector trial: the record a UIKit host draws an `svg` from, lowered at
//! build, and the measures its checks compare with a browser.

pub mod census;
pub mod geometry;
pub use exact_vector::record;
pub mod seed;
pub mod lower {
    pub use crate::seed::Seed;
    pub use exact_vector::lower::{Lowered, Refusal};
    pub fn lower_plan(plan: &exact_plan::Plan, seed: Option<Seed>) -> (Vec<Lowered>, Vec<Refusal>) {
        let rewrite = |d: &str| crate::seed::rewrite(d, seed.unwrap());
        exact_vector::lower::lower_plan(plan, seed.map(|_| &rewrite as &dyn Fn(&str) -> String))
    }
}

use std::path::Path;

use serde_json::{json, Value};

/// Compile an app and lower its `svg`s: the records, their measures at
/// their layout box, and the binary form, as one JSON document.
pub fn corpus(app: &Path, seed: Option<lower::Seed>) -> Result<Value, String> {
    let plan = contract::compile_path(&app.join("app.contract")).map_err(|e| format!("{e:?}"))?;
    let (lowered, refusals) = lower::lower_plan(&plan, seed);
    let items: Vec<Value> = lowered
        .iter()
        .map(|l| {
            let (w, h) = l.size.unwrap_or((0.0, 0.0));
            let bytes = record::encode(&l.record);
            json!({
                "testId": l.test_id, "site": l.site, "width": w, "height": h,
                "nodeIds": l.node_ids, "record": l.record,
                "measures": geometry::measure(&l.record, w as f64, h as f64),
                "bytes": bytes.len(), "binary": hex(&bytes),
            })
        })
        .collect();
    Ok(json!({ "records": items, "refusals": refusals }))
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// The harness's `corpus.bin`: count:u32, then per record its id (u16
/// length, UTF-8), its box (two f32), its length (u32) and its bytes.
pub fn bundle(app: &Path, out: &Path) -> Result<(), String> {
    let plan = contract::compile_path(&app.join("app.contract")).map_err(|e| format!("{e:?}"))?;
    let (lowered, refusals) = lower::lower_plan(&plan, None);
    if !refusals.is_empty() {
        return Err(format!("refused: {refusals:?}"));
    }
    let mut o = (lowered.len() as u32).to_le_bytes().to_vec();
    for l in &lowered {
        let id = l.test_id.clone().ok_or("every corpus svg has a testId")?;
        let (w, h) = l.size.ok_or("every corpus svg has a constant size")?;
        let bytes = record::encode(&l.record);
        o.extend((id.len() as u16).to_le_bytes());
        o.extend(id.as_bytes());
        o.extend(w.to_le_bytes());
        o.extend(h.to_le_bytes());
        o.extend((bytes.len() as u32).to_le_bytes());
        o.extend(bytes);
    }
    std::fs::write(out, o).map_err(|e| e.to_string())
}
