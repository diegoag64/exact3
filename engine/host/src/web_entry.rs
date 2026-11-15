use exact_location::Refusal;
use exact_plan::Plan;

/// Admit a document load or restore from outside the app on the web.
/// A fragment belongs to the browser and is not passed here; supply the path and query.
pub fn web_entry_url(plan: &Plan, raw: &str) -> Result<String, Refusal> {
    let filtered = exact_location::web_entry_query(raw, |name| {
        plan.query_params.iter().any(|q| plan.str(q.name) == name)
    })?;
    crate::canonical_url(plan, Some(&filtered))
}
