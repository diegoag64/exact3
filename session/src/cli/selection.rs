use super::*;
use crate::api::selection::{Absence, PresentedNode, Query, Selection, Target};

fn unavailable(reason: Absence) -> &'static str {
    match reason {
        Absence::Unselected => "no node is selected",
        Absence::NotMounted => "the authored site is not mounted",
        Absence::Ambiguous => "the authored site is ambiguous",
        Absence::ForeignPublication => "the element belongs to another publication",
    }
}

pub(super) fn describe(selection: &Selection) -> String {
    match selection {
        Selection::Mounted(selected) => {
            let label = selected
                .node
                .test_id
                .clone()
                .unwrap_or_else(|| format!("node {}", selected.node.node.unwrap_or_default()));
            let place = &selected.place;
            format!(
                "selected {label} at {}:{}..{}, source {}, presented {}",
                place.file,
                place.start,
                place.end,
                selected.source_revision,
                selected.presented_revision,
            )
        }
        Selection::Absent { reason } => unavailable(*reason).into(),
        Selection::Stale(stale) => format!(
            "selection.stale: {} changed from {} to {}; select a mounted declaration",
            stale.file, stale.from_revision, stale.to_revision,
        ),
    }
}

pub(super) fn ask_selection(
    r: &Request,
    client: &Client,
    query: Query,
) -> Result<Selection, Diagnostic> {
    ask(
        client,
        Op::Selection {
            host: r.host.map(str::to_owned),
            query,
        },
        |answer| match answer {
            Answer::Selection(result) => {
                Ok(result.map_err(|error| explained(ids::SESSION_REFUSED, error)))
            }
            Answer::Host(value) => Ok(
                match serde_json::from_value::<exact_session_host::Answer>(value) {
                    Ok(answer) => Err(match answer.result {
                        Err(error) => *error,
                        Ok(answer) => other(answer),
                    }),
                    Err(error) => Err(internal(&error.to_string())),
                },
            ),
            other => Err(other),
        },
    )?
}

pub(super) struct Subject {
    pub address: String,
    pub label: String,
    pub selected: Option<PresentedNode>,
    file: Option<String>,
}

impl Subject {
    pub fn named(name: &str) -> Self {
        Self {
            address: name.into(),
            label: name.into(),
            selected: None,
            file: None,
        }
    }

    pub fn host_read(&self, property: Option<&str>) -> Record {
        if let Some(expected) = &self.selected {
            return Record::Selected {
                expected: expected.clone(),
                property: property.map(str::to_owned),
            };
        }
        match property {
            Some(property) => Record::StyleTrace {
                test_id: self.address.clone(),
                property: property.into(),
            },
            None => Record::Inspect(self.address.clone()),
        }
    }

    pub fn engine_read(
        &self,
        client: &Client,
        property: Option<&str>,
    ) -> Result<Hosted, Diagnostic> {
        let expected = self
            .selected
            .clone()
            .ok_or_else(|| internal("expected a selected node"))?;
        ask(
            client,
            Op::Selected {
                expected,
                property: property.map(str::to_owned),
            },
            pick!(Answer::Selected, read => read),
        )?
        .map_err(|error| explained(ids::SESSION_REFUSED, error))
    }

    pub fn source(&self, app: &Path) -> Result<Option<crate::authored::Sources>, Diagnostic> {
        self.file
            .as_deref()
            .zip(self.selected.as_ref())
            .map(|(file, selected)| snapshot(app, file, &selected.source_revision))
            .transpose()
    }

    pub fn check_source(&self, app: &Path) -> Result<(), Diagnostic> {
        self.source(app).map(|_| ())
    }
}

pub(super) fn snapshot(
    app: &Path,
    file: &str,
    revision: &str,
) -> Result<crate::authored::Sources, Diagnostic> {
    let refused = |error| explained(ids::SESSION_REFUSED, error);
    let sources = crate::authored::Sources::read(app).map_err(refused)?;
    sources.verify(revision, file).map_err(refused)?;
    Ok(sources)
}

pub(super) fn subject(r: &Request, client: &Client) -> Result<Subject, Diagnostic> {
    if let Some(target) = &r.target {
        return Ok(Subject::named(target));
    }
    if r.host == Some("ios") {
        return Err(explained(ids::SESSION_NO_TARGET, "give a test id on ios"));
    }
    match ask_selection(r, client, Query::Current)? {
        Selection::Mounted(selected) => {
            let node = selected
                .node
                .node
                .ok_or_else(|| internal("selection answered without a node"))?;
            let address = format!("node {node}");
            let label = selected.node.test_id.unwrap_or_else(|| address.clone());
            Ok(Subject {
                address,
                label,
                selected: Some(PresentedNode {
                    node,
                    site: selected.node.site,
                    keys: selected
                        .node
                        .keys
                        .ok_or_else(|| internal("selection answered without row keys"))?,
                    presented: selected.presented_revision,
                    source_revision: selected.source_revision,
                }),
                file: Some(selected.place.file),
            })
        }
        stale @ Selection::Stale(_) => Err(explained(ids::SESSION_REFUSED, describe(&stale))),
        Selection::Absent { reason } => Err(explained(
            ids::SESSION_NO_TARGET,
            format!(
                "{}; give a target or select a mounted node",
                unavailable(reason)
            ),
        )),
    }
}

fn target_query(request: &Request) -> Result<(String, Target), Diagnostic> {
    let refused = |message| explained(ids::SESSION_REFUSED, message);
    match (request.target.as_deref(), request.string("point")) {
        (Some(name), None) => {
            let target = match name.strip_prefix("node ") {
                Some(id) => Target::Node(
                    id.parse()
                        .map_err(|_| refused("give a current node number after `node`"))?,
                ),
                None => Target::TestId(name.into()),
            };
            Ok((name.into(), target))
        }
        (None, Some(point)) if request.host == Some("web") => {
            let parsed = point.split_once(',').and_then(|(x, y)| {
                let x: f64 = x.trim().parse().ok()?;
                let y: f64 = y.trim().parse().ok()?;
                (x.is_finite() && y.is_finite()).then_some([x, y])
            });
            let parsed = parsed
                .ok_or_else(|| refused("give two finite CSS pixel coordinates as `--point x,y`"))?;
            Ok((point.into(), Target::Point(parsed)))
        }
        (None, Some(_)) => Err(refused(
            "points are read on the web host; give a test id on the engine",
        )),
        _ => Err(refused("give one test id, node number or web point")),
    }
}

pub fn select(request: &Request) -> Outcome {
    run(request, |r, client| {
        let (name, target) = target_query(r)?;
        let selected = ask_selection(r, client, Query::Select(target))?;
        match selected {
            Selection::Mounted(_) => Ok(answer(client, selected)),
            Selection::Stale(_) => Err(explained(ids::SESSION_REFUSED, describe(&selected))),
            Selection::Absent { reason } => Err(explained(
                ids::SESSION_NO_TARGET,
                format!(
                    "`{name}`: {}; select a uniquely mounted test id or point",
                    unavailable(reason)
                ),
            )),
        }
    })
}

pub fn deselect(request: &Request) -> Outcome {
    run(request, |r, client| {
        Ok(answer(client, ask_selection(r, client, Query::Deselect)?))
    })
}

fn answer(client: &Client, selection: Selection) -> Outcome {
    let text = format!("{}\n", describe(&selection));
    Outcome::new(
        json!({"checkpoint":client.checkpoint(),"selection":selection}),
        text,
    )
}
