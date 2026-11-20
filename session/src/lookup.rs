//! The development side table joins the session's inspected node to its compiler site.
use super::*;
use exact_engine_api::Site;

fn failure(why: impl Into<String>) -> Diagnostic {
    explained(ids::SESSION_REFUSED, why)
}

pub(super) fn site(
    r: &Request,
    client: &Client,
    subject: &selection::Subject,
) -> Result<(String, Site, Option<crate::authored::Sources>), Diagnostic> {
    match r.host {
        Some("web") if r.target.is_some() => match on(
            client,
            "web",
            Record::PublishedSite(subject.address.clone()),
        )? {
            Hosted::PublishedSite {
                file,
                site,
                source_revision,
            } => {
                let sources = selection::snapshot(&r.cwd, &file, &source_revision)?;
                Ok((file, site, Some(sources)))
            }
            other => Err(super::other(other)),
        },
        Some(host) => match on(client, host, subject.host_read(None))? {
            Hosted::Inspected { file, site } => Ok((file, site, None)),
            other => Err(super::other(other)),
        },
        None => {
            if r.target.is_some() {
                let (file, site, revision) = ask(
                    client,
                    Op::PublishedSite(subject.address.clone()),
                    pick!(Answer::PublishedSite, site => site),
                )?
                .map_err(|error| explained(ids::SESSION_NO_TARGET, error))?;
                let sources = selection::snapshot(&r.cwd, &file, &revision)?;
                return Ok((file, site, Some(sources)));
            }
            match subject.engine_read(client, None)? {
                Hosted::Inspected { file, site } => Ok((file, site, None)),
                other => Err(super::other(other)),
            }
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
        let subject = selection::subject(r, client)?;
        subject.check_source(&r.cwd)?;
        let (nodes, table) = development(r)?;
        let mut parts = subject.address.rsplitn(3, ':');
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
                let (file, site, _) = site(r, client, &subject)?;
                (0..nodes)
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
                format!("`{}` produced no node; choose a declaration's source position or a rendered test id", subject.label)));
        }
        let nodes: Vec<_> = nodes
            .into_iter()
            .map(|(id, at)| json!({"node":id,"place":place(&at.path,at.range,at.position)}))
            .collect();
        let text = serde_json::to_string_pretty(&nodes).expect("nodes serialize");
        Ok(Outcome::new(
            json!({"checkpoint":client.checkpoint(),"subject":subject.label,"nodes":nodes}),
            text,
        ))
    })
}

/// The count of the app's plan nodes and its development side table, compiled from the source
/// as it is now.
fn development(r: &Request) -> Result<(usize, contract::DevelopmentTable), Diagnostic> {
    let (plan, map) = contract::compile_path_mapped(&r.cwd.join("app.contract"))
        .map_err(|e| failure(e.to_string()))?;
    let bytes = plan.encode();
    let table = map.development_table(&bytes, &r.cwd).map_err(failure)?;
    let table = contract::SourceMap::read_development_table(&table, &bytes).map_err(failure)?;
    Ok((plan.nodes.len(), table))
}

/// `file:line:col`, or `file:line` at the line's first character that is not blank.
fn position(r: &Request, place: &str) -> Option<(String, u32, u32)> {
    let mut parts = place.rsplitn(3, ':');
    let (last, middle) = (parts.next()?.parse::<u32>().ok()?, parts.next()?);
    if let (Ok(line), Some(file)) = (middle.parse::<u32>(), parts.next()) {
        return Some((file.into(), line, last));
    }
    let text = std::fs::read_to_string(r.cwd.join(middle)).ok()?;
    let line = text.lines().nth((last as usize).checked_sub(1)?)?;
    let col = line.len() - line.trim_start().len() + 1;
    Some((middle.into(), last, col as u32))
}

/// Every node of the current scene that the declaration at a source place made (LLP 1172.025
/// A4): the inverse of `inspect`. The place selects the smallest declarations containing it,
/// as `provenance` does; each of their plan sites answers every node mounted from it, a list
/// row's with the row keys it is under. A place that is no declaration is refused by name; a
/// declaration with nothing mounted now answers no nodes and says so.
pub fn lookup(request: &Request) -> Outcome {
    run(request, |r, client| {
        let (_, table) = development(r)?;
        let subject = target(r);
        let no = |why: String| explained(ids::SESSION_NO_TARGET, why);
        let parsed = position(r, subject);
        let declared = (parsed.as_ref()).map_or(vec![], |(f, l, c)| table.nodes_at(f, *l, *c));
        let sites: Vec<u64> = declared.iter().map(|(site, _)| *site).collect();
        // Asked even for no site, so that a refusal states the checkpoint of the host aimed at.
        let nodes = match r.host {
            Some(host) => match on(client, host, Record::Mounted(sites.clone()))? {
                Hosted::Mounted(nodes) => nodes,
                other => return Err(super::other(other)),
            },
            None => ask(
                client,
                Op::Mounted(sites.clone()),
                pick!(Answer::Mounted, m => m),
            )?,
        };
        let (file, line, col) = parsed.ok_or_else(|| {
            no(format!(
                "`{subject}` is no source place; give file:line:col or file:line"
            ))
        })?;
        let Some((_, at)) = declared.first() else {
            return Err(no(format!(
                "{file}:{line}:{col} is no declaration that makes a node; choose a place inside a view's element"
            )));
        };
        let declaration = place(&at.path, at.range, at.position);
        let [line, col, end_line, end_col] = at.position;
        let mut text = format!("{}:{line}:{col}-{end_line}:{end_col}", at.path);
        if nodes.is_empty() {
            text += " is a declaration with no node mounted now\n";
        }
        for n in &nodes {
            let id = n
                .test_id
                .as_deref()
                .map_or("absent".into(), |t| format!("{t:?}"));
            let keys = n
                .keys
                .as_ref()
                .map_or("absent".into(), |k| format!("[{}]", k.join(", ")));
            let node = n.node.map_or("absent".into(), |n| n.to_string());
            text += &format!("\nnode {node} site {} keys {keys} test id {id}", n.site);
        }
        let result = json!({"checkpoint": client.checkpoint(), "subject": subject,
            "declaration": declaration, "sites": sites, "nodes": nodes});
        Ok(Outcome::new(result, text.trim_end().to_string() + "\n"))
    })
}

pub(super) fn inspection(
    r: &Request,
    client: &Client,
    file: &str,
    site: &Site,
    subject: &selection::Subject,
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
        let test_id = subject.address.clone();
        let value = if r.target.is_none() {
            style_reader::read_trace(r.host, client, subject, property)?
                .into_iter()
                .next()
                .map(|row| row.value)
        } else {
            match r.host {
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
            .map_err(failure)?
        };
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
