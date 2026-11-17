//! Build-time vector catalogue. Hosts receive bounded records and never parse SVG.
pub mod lower;
pub mod record;

/// App-owned catalogue: count:u32, then (plan site:u32, byte count:u32, record bytes).
/// Refusals are collected before any bytes are published.
pub fn bake(plan: &exact_plan::Plan) -> Result<Vec<u8>, String> {
    let (records, refused) = lower::lower_plan(plan, None);
    if !refused.is_empty() {
        return Err(refused
            .iter()
            .map(|r| format!("svg plan node {}: {}; {}", r.site, r.what, r.fix))
            .collect::<Vec<_>>()
            .join("\n"));
    }
    let mut bytes = (records.len() as u32).to_le_bytes().to_vec();
    for r in records {
        let record = record::encode(&r.record);
        bytes.extend(r.site.to_le_bytes().into_iter().chain((record.len() as u32).to_le_bytes()).chain(record));
    }
    Ok(bytes)
}
