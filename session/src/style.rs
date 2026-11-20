//! Both style and why read the same development resolution record.
use super::*;
use exact_style_api::{StyleOrigin, StyleRange, StyleTrace};

fn range(r: &StyleRange) -> String {
    format!("{}:{}:{}", r.file, r.line, r.col)
}
fn origin(o: &StyleOrigin, app: &Path, out: &mut String) -> Result<(), String> {
    match o {
        StyleOrigin::Authored { range: r } => {
            out.push_str(&format!("  authored at {}\n", range(r)))
        }
        StyleOrigin::Shared {
            declaration,
            applying,
        } => out.push_str(&format!(
            "  shared style at {} applied at {}\n",
            range(declaration),
            range(applying)
        )),
        StyleOrigin::ComponentDefault { range: r } => {
            out.push_str(&format!("  component default at {}\n", range(r)))
        }
        StyleOrigin::Token {
            name: token_name,
            binding,
            links,
        } => {
            origin(binding, app, out)?;
            for link in links {
                let source =
                    std::fs::read_to_string(app.join(&link.file)).map_err(|e| e.to_string())?;
                let declaration = source
                    .get(link.start as usize..link.end as usize)
                    .ok_or("token source range is invalid; rebuild development sites")?;
                let name = declaration
                    .split(|c: char| c.is_whitespace() || c == ':' || c == '=')
                    .next()
                    .filter(|s| !s.is_empty())
                    .ok_or("token source has no name; rebuild development sites")?;
                if name == "when" {
                    let condition = declaration.split(':').next().unwrap_or(declaration).trim();
                    out.push_str(&format!(
                        "  token {token_name} {condition} at {}\n",
                        range(link)
                    ));
                } else {
                    out.push_str(&format!("  token {name} at {}\n", range(link)));
                }
            }
        }
        StyleOrigin::Omitted { record, default } => {
            out.push_str(&format!(
                "  omitted {} at {}\n  alias {} at {}\n  dial {}: {} = {} at {}\n",
                record.token,
                range(&record.applying),
                record.token,
                range(&record.alias),
                record.dial,
                record.kind,
                record.value,
                range(&record.declaration)
            ));
            origin(default, app, out)?;
        }
        StyleOrigin::Inherited { node, property } => {
            out.push_str(&format!("  inherited from node {node} {property}\n"))
        }
        StyleOrigin::Default { owner } => out.push_str(&format!(
            "  {} default\n",
            match owner {
                exact_style_api::DefaultOwner::Css => "CSS",
                exact_style_api::DefaultOwner::Platform => "platform",
            }
        )),
    }
    Ok(())
}
fn text(trace: &StyleTrace, app: &Path) -> Result<String, String> {
    let mut out = String::new();
    for row in trace {
        out.push_str(&format!(
            "node {} {} = {}\n",
            row.node, row.property, row.value
        ));
        origin(&row.origin, app, &mut out)?;
        if let Some(selection) = &row.selection {
            if let Some(winner) = selection.winner {
                out.push_str(&format!(
                    "  winning declaration at {}\n",
                    range(&selection.candidates[winner])
                ));
            }
            for input in &selection.inputs {
                use exact_style_api::SelectionInput::*;
                let reason = match input {
                    Condition { value, reads } => {
                        format!("condition = {value}; reads {}", reads.join(", "))
                    }
                    State { name, value, reads } => {
                        format!("state :{name} = {value}; reads {}", reads.join(", "))
                    }
                    Mode { axis, value } => format!("effective mode {axis}={value}"),
                };
                out.push_str(&format!("  {reason}\n"));
            }
            for (i, candidate) in selection.candidates.iter().enumerate() {
                if Some(i) != selection.winner {
                    out.push_str(&format!(
                        "  declaration at {} loses this selection\n",
                        range(candidate)
                    ));
                }
            }
        }
    }
    Ok(out)
}
pub(super) fn read_trace(
    host: Option<&str>,
    client: &Client,
    subject: &selection::Subject,
    property: &str,
) -> Result<StyleTrace, Diagnostic> {
    match host {
        None if subject.selected.is_some() => match subject.engine_read(client, Some(property))? {
            Hosted::StyleTrace(trace) => Ok(trace),
            answer => Err(other(answer)),
        },
        None => ask(
            client,
            Op::StyleTrace {
                target: subject.address.clone(),
                property: property.into(),
            },
            pick!(Answer::StyleTrace, t => t),
        )?
        .map_err(|error| explained(ids::SESSION_NO_TARGET, error)),
        Some(host) => match on(client, host, subject.host_read(Some(property)))? {
            Hosted::StyleTrace(trace) => Ok(trace),
            answer => Err(other(answer)),
        },
    }
}

pub fn read(request: &Request, why: bool) -> Outcome {
    run(request, |r, client| {
        let property = request.string("property").unwrap_or_default().to_string();
        exact_style::style_property(&property).map_err(|e| explained(ids::SESSION_NO_TARGET, e))?;
        let subject = if why {
            selection::Subject::named(target(r))
        } else {
            selection::subject(r, client)?
        };
        subject.check_source(&r.cwd)?;
        let trace = read_trace(r.host, client, &subject, &property)?;
        let value = trace
            .first()
            .ok_or_else(|| internal("the style reader returned no record"))?
            .value
            .clone();
        let text = text(&trace, &r.cwd).map_err(|e| explained(ids::SESSION_NO_TARGET, e))?;
        let result = if why {
            json!({"checkpoint":client.checkpoint(),"session":session_name(r),"subject":subject.label,"text":text,"why":{"style":trace}})
        } else {
            json!({"checkpoint":client.checkpoint(),"target":subject.label,"property":property,"value":value,"origin":trace[0].origin,"chain":trace})
        };
        Ok(Outcome::new(result, text))
    })
}
