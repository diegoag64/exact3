//! Three typed chain records addressed by reader/property key.
use super::SelectionTable;
use exact_style_api::OmittedReader;
use serde_json::Value;
pub(super) type Records = std::collections::BTreeMap<u64, Result<OmittedReader, String>>;

/// Decode once when the development table is installed; keep one representation.
pub(super) fn decode(payload: &mut Value) -> Result<Records, String> {
    let raw = payload
        .as_object_mut()
        .ok_or("invalid selection payload; rebuild development sites")?
        .remove("omitted")
        .unwrap_or(Value::Null);
    let mut records = Records::new();
    if raw.is_null() {
        return Ok(records);
    }
    for (key, value) in raw
        .as_object()
        .ok_or("invalid omitted table; rebuild development sites")?
    {
        let key = key
            .parse()
            .map_err(|_| "invalid omitted key; rebuild development sites")?;
        let record = if let Some(refused) = value.get("refused") {
            Err(refused
                .as_str()
                .ok_or("invalid omitted refusal; rebuild development sites")?
                .into())
        } else {
            serde_json::from_value::<OmittedReader>(value.clone())
                .map_err(|e| format!("invalid omitted chain: {e}; rebuild development sites"))
                .and_then(|record| {
                    if record.token.is_empty()
                        || record.dial.is_empty()
                        || record.kind != "color"
                        || record.value != "inherit"
                        || [&record.applying, &record.alias, &record.declaration]
                            .iter()
                            .any(|r| r.file.is_empty() || r.start >= r.end)
                    {
                        Err("invalid omitted chain; rebuild development sites".into())
                    } else {
                        Ok(record)
                    }
                })
        };
        records.insert(key, record);
    }
    Ok(records)
}
impl SelectionTable {
    pub fn omitted(&self, key: u64) -> Result<Option<OmittedReader>, String> {
        self.omitted_counted(key, &mut 0)
    }
    /// Count applying, alias and dial records; decoding belongs to installation.
    pub fn omitted_counted(
        &self,
        key: u64,
        visits: &mut usize,
    ) -> Result<Option<OmittedReader>, String> {
        *visits += 1;
        let Some(record) = self.2.get(&key) else {
            return Ok(None);
        };
        #[cfg(test)]
        if self.1["seed_scan"] == true {
            for _ in self.2.values() {
                *visits += 1;
            }
        }
        let record = record.as_ref().map_err(Clone::clone)?;
        *visits += 2;
        Ok(Some(record.clone()))
    }
}
#[cfg(test)]
#[path = "omitted_tests.rs"]
mod tests;
