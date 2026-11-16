//! The development side table joins the session's inspected node to its compiler site.
use super::*;
use exact_engine_api::Site;

fn failure(why: impl Into<String>) -> Diagnostic {
    explained(ids::SESSION_REFUSED, why)
}

pub(super) fn site(r: &Request, client: &Client) -> Result<(String, Site), Diagnostic> {
    match r.host {
        Some(host) => match on(client, host, Record::Inspect(target(r).into()))? {
            Hosted::Inspected { file, site } => Ok((file, site)),
            other => Err(super::other(other)),
        },
        None => {
            let node = find(client, target(r))?;
            let Answered::Site(site) = sync(client, Question::Site { node })? else {
                return Err(internal("the node answered no site"));
            };
            let files = texts(sync(client, Question::Sources)?)?;
            let file = files
                .get(site.source.file as usize)
                .cloned()
                .ok_or_else(|| failure("the site's source is absent; reopen the app"))?;
            Ok((file, site))
        }
    }
}

fn place(path: &str, range: [u32; 2], position: [u32; 4]) -> Value {
    json!({"file":path,"start":range[0],"end":range[1],"line":position[0],
        "col":position[1],"end_line":position[2],"end_col":position[3]})
}

/// A source position answers every smallest compiler node at that extent. A test id
/// follows the existing Inspect record in the other direction, without another host op.
pub fn provenance(request: &Request) -> Outcome {
    run(request, |r, client| {
        let (plan, map) = contract::compile_path_mapped(&r.cwd.join("app.contract"))
            .map_err(|e| failure(e.to_string()))?;
        let bytes = plan.encode();
        let table = map.development_table(&bytes, &r.cwd).map_err(failure)?;
        let table = contract::SourceMap::read_development_table(&table, &bytes).map_err(failure)?;
        let subject = target(r);
        let mut parts = subject.rsplitn(3, ':');
        let parsed = (|| {
            Some((
                parts.next()?.parse::<u32>().ok()?,
                parts.next()?.parse::<u32>().ok()?,
                parts.next()?,
            ))
        })();
        let nodes = match parsed {
            Some((col, line, file)) => table.nodes_at(file, line, col),
            None => {
                let (file, site) = site(r, client)?;
                (0..plan.nodes.len())
                    .filter_map(|id| {
                        let at = table.get(0, id as u64)?;
                        (at.path == file && at.range == [site.source.start, site.source.end])
                            .then_some((id as u64, at))
                    })
                    .collect()
            }
        };
        if nodes.is_empty() {
            return Err(explained(ids::SESSION_NO_TARGET,
                format!("`{subject}` produced no node; choose a declaration's source position or a rendered test id")));
        }
        let nodes: Vec<_> = nodes
            .into_iter()
            .map(|(id, at)| json!({"node":id,"place":place(&at.path,at.range,at.position)}))
            .collect();
        let text = serde_json::to_string_pretty(&nodes).expect("nodes serialize");
        Ok(Outcome::new(
            json!({"checkpoint":client.checkpoint(),"subject":subject,"nodes":nodes}),
            text,
        ))
    })
}

pub(super) fn inspection(
    r: &Request,
    client: &Client,
    file: &str,
    site: &Site,
) -> Result<(Value, Vec<Value>), Diagnostic> {
    let (plan, map) = contract::compile_path_mapped(&r.cwd.join("app.contract"))
        .map_err(|e| failure(e.to_string()))?;
    let bytes = plan.encode();
    let table = map.development_table(&bytes, &r.cwd).map_err(failure)?;
    let rows: Value =
        serde_json::from_str(&map.json(&bytes)).map_err(|e| internal(&e.to_string()))?;
    let table =
        contract::SourceMap::read_development_table(&table, &plan.encode()).map_err(failure)?;
    let (id, at) = (0..plan.nodes.len())
        .find_map(|id| {
            let at = table.get(0, id as u64)?;
            (at.path == file && at.range == [site.source.start, site.source.end])
                .then_some((id, at))
        })
        .ok_or_else(|| {
            failure("the source differs from the inspected publication; reopen the app")
        })?;
    let params = contract::forma_params::params_of(&r.cwd.join("app.contract"));
    let text = std::fs::read_to_string(r.cwd.join("app.forma")).ok();
    let designs = contract::forma_levels::Designs::read(
        "app.forma",
        text.as_deref(),
        &params,
        &contract_lower::forma_vocab(),
    );
    let mut styles = vec![];
    for binding in rows["nodes"][id]["bindings"]
        .as_array()
        .into_iter()
        .flatten()
    {
        let property = binding["row"].as_str().unwrap_or_default();
        // These are the style observations the host contract currently reads.
        if !["text_color", "row_gap"].contains(&property) {
            continue;
        }
        let test_id = target(r).to_string();
        let value = match r.host {
            Some(host) => match on(
                client,
                host,
                Record::Style {
                    test_id,
                    property: property.into(),
                },
            )? {
                Hosted::Style(value) => Ok(value),
                answer => return Err(other(answer)),
            },
            None => ask(
                client,
                Op::Style {
                    test_id,
                    property: property.into(),
                },
                pick!(Answer::Style,v=>v),
            )?,
        }
        .map_err(failure)?;
        let origin = match site.tokens.iter().find(|(p, _)| p == property) {
            Some((_, name)) => {
                let token = designs
                    .app
                    .as_ref()
                    .and_then(|d| d.tokens.iter().find(|t| t.name.value == *name))
                    .ok_or_else(|| {
                        failure(format!(
                            "token `{name}` has no app design place; inspect its package design"
                        ))
                    })?;
                json!({"kind":"token","name":name,"place":{"file":"app.forma","line":token.value.line,"col":token.value.col}})
            }
            None => {
                let mut at = binding["at"].clone();
                if let Some(file) = at["file"].as_str() {
                    let public = Path::new(file).strip_prefix(&r.cwd).map_err(|_| {
                        failure("the style is outside the app; inspect its package design")
                    })?;
                    at["file"] = json!(public.to_string_lossy());
                }
                json!({"kind":if binding["origin"] == "own" {"literal"} else {"rule"},"place":at})
            }
        };
        styles.push(json!({"property":property,"value":value,"origin":origin}));
    }
    Ok((place(file, at.range, at.position), styles))
}
