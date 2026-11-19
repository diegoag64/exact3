//! The document owns metadata; embedded mounts never write it (LLP 1172.011 E14).
use crate::plan::Plan;
use exact_kernel::PropId;

pub(crate) fn field(id: PropId) -> Option<&'static str> {
    Some(match id {
        PropId::HeadTitle => "title",
        PropId::HeadDescription => "description",
        PropId::HeadStatus => "status",
        _ => return None,
    })
}
pub(crate) fn enabled(plan: &Plan) -> bool {
    plan.nodes
        .iter()
        .any(|n| n.node_type == exact_kernel::NodeType::Head as u8)
}
pub(crate) fn document(
    mut html: String,
    head: &exact_runner::head::Head,
) -> Result<String, String> {
    if let Some(title) = &head.title {
        let start = html
            .find("<title>")
            .ok_or("restore the document title seam")?;
        let end = html[start..]
            .find("</title>")
            .ok_or("restore the document title closing tag")?
            + start;
        html.replace_range(start + 7..end, &crate::projection::escape(title));
    }
    if let Some(description) = &head.description {
        html = crate::active::events::replace_once(
            &html,
            "</head>",
            &format!(
                "<meta name=\"description\" content=\"{}\"></head>",
                crate::projection::escape(description)
            ),
        )?;
    }
    Ok(html)
}
pub(crate) fn wire(
    plan: &Plan,
    html: String,
    census: &crate::census::Census,
    patch_row: bool,
) -> Result<String, String> {
    if !enabled(plan) || !census.document {
        return Ok(html);
    }
    let html = if patch_row {
        patch(plan, html, census)?
    } else {
        html
    };
    let helper = format!(
        "const headDefault={};{}",
        crate::resource::quote(&census.title),
        include_str!("head.js")
    );
    crate::active::events::replace_once(
        &html,
        "<script>(()=>{",
        &format!("<script>(()=>{{{helper}"),
    )
}

pub(crate) fn patch(
    plan: &Plan,
    dom: String,
    census: &crate::census::Census,
) -> Result<String, String> {
    if !enabled(plan) || !census.document {
        return Ok(dom);
    }
    crate::active::events::replace_once(
        &dom,
        "for(const node of old.values())node.remove();}",
        "for(const node of old.values())node.remove();if(parent===r)documentHead();}",
    )
}
fn query_independent(plan: &Plan) -> bool {
    if !plan.resources.is_empty() || !plan.mutations.is_empty() {
        return false;
    }
    for (i, node) in plan
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.node_type == exact_kernel::NodeType::Head as u8)
    {
        let mut codes = node
            .bindings
            .iter()
            .map(|b| plan.binding(b).expr)
            .collect::<Vec<_>>();
        let mut parent = Some(exact_plan::NodesId(i as u32));
        while let Some(id) = parent {
            let node = plan.node(id);
            let mut arm = node.arm;
            while let Some(id) = arm {
                let region = plan.region(plan.arm(id).region);
                codes.extend([region.subject, region.key]);
                arm = region.arm;
            }
            parent = node.parent;
        }
        if codes
            .into_iter()
            .any(|c| crate::url_inputs::reads(plan, c, false).is_some())
        {
            return false;
        }
    }
    true
}

/// Explicit cold entries complement URLs discovered from visible links.
pub(crate) fn entry_documents(
    plan: &Plan,
    entries: Option<&serde_json::Value>,
    documents: &mut Vec<(String, String)>,
    table: &mut Vec<u8>,
) -> Result<(), String> {
    let Some(entries) = entries else {
        return Ok(());
    };
    let entries = entries
        .as_array()
        .ok_or("web_entries needs an array of URLs")?;
    let mut rows: Vec<serde_json::Value> =
        serde_json::from_slice(table).map_err(|e| e.to_string())?;
    for value in entries {
        let url = value.as_str().ok_or("web_entries needs URL strings")?;
        if crate::routes::address(plan, url)? != url {
            return Err(format!("Noncanonical web entry {url}"));
        }
        if documents.iter().any(|(u, _)| u == url) {
            continue;
        }
        if documents.len() >= 64 {
            return Err("Cold document URL closure exceeds 64 URLs".into());
        }
        let file = format!("head/{}.html", documents.len());
        rows.insert(
            0,
            serde_json::json!({"url":url,"document":file,"head_path":false}),
        );
        documents.push((url.into(), file));
    }
    *table = serde_json::to_vec(&rows).unwrap();
    Ok(())
}

/// Known links are cold entries too; a parameter shell cannot supply their head.
pub(crate) fn cold_documents(
    plan: &Plan,
    documents: &mut Vec<(String, String)>,
    table: &mut Vec<u8>,
) -> Result<(), String> {
    if !enabled(plan) {
        return Ok(());
    }
    const LIMIT: usize = 64;
    if documents.len() > LIMIT {
        return Err(format!(
            "Cold document URL closure exceeds {LIMIT} URLs; reduce its build-time closure"
        ));
    }
    let mut seen = documents
        .iter()
        .map(|(url, _)| url.clone())
        .collect::<std::collections::BTreeSet<_>>();
    let mut rows: Vec<serde_json::Value> = serde_json::from_slice(table)
        .map_err(|e| format!("Read the route table before publishing heads: {e}"))?;
    let path_heads = query_independent(plan);
    let mut at = 0;
    while at < documents.len() {
        let runner = crate::projection::boot(exact_plan::Plan::clone(plan), &documents[at].0)
            .map_err(|d| d.message)?;
        let mut pending = runner.kernel().roots().to_vec();
        let mut targets = std::collections::BTreeSet::new();
        while let Some(id) = pending.pop() {
            if runner.inactive(id) {
                continue;
            }
            let node = runner
                .kernel()
                .node(id)
                .ok_or("A cold document lost its node")?;
            pending.extend(node.child_nodes().map(|n| n.id));
            if let Some(raw) = node.props.str(PropId::Href) {
                let target = raw.split('#').next().unwrap();
                if target.starts_with('/') && !target.starts_with("//") {
                    targets.insert(crate::routes::href(plan, target)?);
                }
            }
        }
        drop(runner);
        for url in targets {
            if seen.insert(url.clone()) {
                if documents.len() >= LIMIT {
                    return Err(format!("Cold document links exceed {LIMIT} URLs; make their build-time URL closure finite or provide a request renderer"));
                }
                let file = format!("head/{}.html", documents.len());
                rows.insert(0, serde_json::json!({"url":url,"document":file,"head_path":path_heads&&!url.contains('?')}));
                documents.push((url, file));
            }
        }
        at += 1;
    }
    *table = serde_json::to_vec(&rows)
        .map_err(|e| format!("Write the cold document route table: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn seeded_head_hooks_refuse_missing_and_duplicate_anchors() {
        let plan = contract::compile_path(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/root-head.contract")
                .as_path(),
        )
        .unwrap();
        let plan = crate::plan::Plan::new(&plan);
        let mut census = crate::census::Census::default();
        census.document = true;
        let source = "<script>(()=>{for(const node of old.values())node.remove();}";
        assert!(wire(&plan, source.into(), &census, true).is_ok());
        for anchor in [
            "<script>(()=>{",
            "for(const node of old.values())node.remove();}",
        ] {
            for replacement in [String::new(), anchor.repeat(2)] {
                assert!(wire(&plan, source.replace(anchor, &replacement), &census, true).is_err());
            }
        }
    }
}

#[test]
fn seeded_cold_entry_declarations_refuse_invalid_urls_and_growth() {
    let compiled=contract::compile("routes nav\n  home \"/\" render=build\n  away \"/away\" render=build\ncomponent App\n  view\n    text top(nav).name\n").unwrap();
    let plan = Plan::new(&compiled);
    let entries = serde_json::json!(["/away"]);
    let mut docs = vec![("/".into(), "index.html".into())];
    let mut table = b"[]".to_vec();
    entry_documents(&plan, Some(&entries), &mut docs, &mut table).unwrap();
    assert_eq!(docs.len(), 2);
    for value in [
        serde_json::json!({}),
        serde_json::json!([false]),
        serde_json::json!(["/%61way"]),
    ] {
        assert!(
            entry_documents(&plan, Some(&value), &mut docs.clone(), &mut table.clone()).is_err()
        );
    }
    let mut full = (0..64)
        .map(|i| (format!("/entry-{i}"), format!("{i}.html")))
        .collect();
    assert!(entry_documents(&plan, Some(&entries), &mut full, &mut table).is_err());
}
