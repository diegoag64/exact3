//! Decoded immutable records retain their identity and their parsed fields.
use crate::{active::events::replace_once, plan::Plan};
pub(crate) fn wire(plan: &Plan, source: String, transaction: bool) -> Result<String, String> {
    if !crate::expr::Helper::Parsed.needed(plan) || plan.resources.is_empty() {
        return Ok(source);
    }
    let (from, to) = if transaction {
        (
            "return {value:row.decode(parsed)};",
            "return {value:$retain(row.value,row.decode(parsed))};",
        )
    } else {
        (
            "value=resource.decode(parsed)",
            "value=$retain(resource.value,resource.decode(parsed))",
        )
    };
    Ok(format!(
        "{}{}",
        include_str!("number-retain.js"),
        replace_once(&source, from, to)?
    ))
}
#[cfg(test)]
#[path = "number_rows_tests.rs"]
mod tests;
