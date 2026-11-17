//! Build-time vector catalogue. Hosts receive bounded records and never parse SVG.
pub mod lower;
pub mod record;

/// App-owned catalogue: entry count, then (site, byte count, bytes).
/// A zero byte count names an earlier site instead. Paint row sites are relative to the root.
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
    let mut shared = std::collections::BTreeMap::new();
    for mut r in records {
        for row in &mut r.record.rows {
            row.site -= r.site;
        }
        let record = record::encode(&r.record);
        bytes.extend(r.site.to_le_bytes());
        if let Some(site) = shared.get(&record) {
            bytes.extend(0u32.to_le_bytes());
            bytes.extend(u32::to_le_bytes(*site));
        } else {
            bytes.extend((record.len() as u32).to_le_bytes());
            bytes.extend(&record);
            shared.insert(record, r.site);
        }
    }
    Ok(bytes)
}
