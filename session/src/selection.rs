//! A selection changes a checkpoint without running an app turn.
use super::State;
use crate::{Carries, Provenance, Resolved};
use exact_engine_api::{Answered, Question};
use exact_session_host::selection::{
    Absence, Found, Identity, Place, PresentedNode, Query, Selection, Target,
};

struct Edit {
    after: (usize, usize),
    digest: u64,
    mount: Option<Identity>,
}

#[derive(Default)]
pub(super) struct History(Vec<Edit>);

impl History {
    pub(super) fn len(&self) -> usize {
        self.0.len()
    }

    pub(super) fn truncate(&mut self, count: usize) {
        self.0.truncate(count);
    }

    pub(super) fn current(&self) -> Option<&Identity> {
        self.0.last().and_then(|edit| edit.mount.as_ref())
    }

    pub(super) fn push(&mut self, after: (usize, usize), mount: Option<Identity>) {
        let prior = self.0.last().map_or(0, |edit| edit.digest);
        let digest = crate::digest(prior, format!("{after:?} {mount:?}").as_bytes());
        self.0.push(Edit {
            after,
            digest,
            mount,
        });
    }

    pub(super) fn before(&self, at: (usize, usize)) -> usize {
        self.0.partition_point(|edit| edit.after < at)
    }

    pub(super) fn includes(&self, at: (usize, usize), count: usize) -> bool {
        let after = self.0.partition_point(|edit| edit.after <= at);
        (self.before(at)..=after).contains(&count)
    }

    pub(super) fn checkpoint(&self, (turns, digest): (u64, u64), count: usize) -> String {
        let digest = match count.checked_sub(1) {
            Some(index) => crate::digest(digest, &self.0[index].digest.to_le_bytes()),
            None => digest,
        };
        crate::api::checkpoint(turns + count as u64, digest)
    }
}

impl<E: Carries + Resolved + Provenance> State<E> {
    pub(super) fn style_selection(
        &mut self,
    ) -> Result<(String, crate::edit::SelectedSite), exact_diag::Diagnostic> {
        use crate::edit::{held, no_selection, selected_site};
        let selected =
            held(self.select(Query::Current).map_err(no_selection)?).map_err(no_selection)?;
        let expected = selected.presented_node().map_err(no_selection)?;
        let exact_session_host::Answered::Inspected { file, site } =
            self.read_selected(&expected, None).map_err(no_selection)?
        else {
            unreachable!("a selected declaration answers its authored site")
        };
        let app = self
            .app
            .as_deref()
            .ok_or_else(|| no_selection("The session holds no app"))?;
        selected_site(app, selected, file, &site, None)
    }

    pub(super) fn show(
        &mut self,
        target: Option<String>,
    ) -> Result<Option<(Vec<String>, Selection)>, String> {
        let texts = match target {
            None => self.engine.screen()?,
            Some(test_id) => {
                let read = (|| {
                    let Ok(Answered::Node(Some(node))) =
                        self.engine.sync(Question::Find { test_id })
                    else {
                        return Ok(None);
                    };
                    match self.engine.sync(Question::Text { node }) {
                        Ok(Answered::Texts(texts)) => Ok(Some(texts)),
                        other => Err(format!("the node did not answer its texts: {other:?}")),
                    }
                })();
                self.absorb(None);
                let Some(texts) = read? else {
                    return Ok(None);
                };
                texts
            }
        };
        let selection = self.select(Query::Current)?;
        Ok(Some((texts, selection)))
    }

    pub(super) fn select(&mut self, query: Query) -> Result<Selection, String> {
        let current = self.selection.current();
        let (target, held) = match query {
            Query::Select(target) => (Some(target), None),
            Query::Current => {
                let Some(identity) = current else {
                    return Ok(Selection::unselected());
                };
                let mut identity = identity.clone();
                let cursor = self
                    .selection
                    .0
                    .last()
                    .expect("a held selection has an event")
                    .after
                    .1;
                let edits = self
                    .source_shifts
                    .partition_point(|(after, _)| *after <= cursor);
                for (_, shift) in &self.source_shifts[edits..] {
                    if let Err(stale) = shift.apply(&mut identity) {
                        return Ok(Selection::Stale(stale));
                    }
                }
                let sources = self.authored()?;
                let place = match sources.resolve(&identity) {
                    Ok(place) => place,
                    Err(stale) => return Ok(Selection::Stale(stale)),
                };
                (None, Some((identity.keys, place)))
            }
            Query::Deselect => {
                if current.is_some() {
                    self.selection
                        .push((self.journal.len(), self.between.len()), None);
                }
                return Ok(Selection::unselected());
            }
        };
        let picked = self.selected_node(target.as_ref(), held.as_ref())?;
        if target.is_some() {
            if let Selection::Mounted(selected) = &picked {
                let identity = self
                    .authored()?
                    .identity(
                        selected.place.clone(),
                        selected
                            .node
                            .keys
                            .clone()
                            .expect("a selected node has row keys"),
                        selected.node.test_id.as_deref(),
                    )
                    .ok_or("the declaration's source is absent; reopen the app")?;
                if self.selection.current() != Some(&identity) {
                    self.selection
                        .push((self.journal.len(), self.between.len()), Some(identity));
                }
            }
        }
        Ok(picked)
    }

    fn authored(&self) -> Result<&crate::authored::Sources, String> {
        self.authored
            .as_ref()
            .ok_or("the engine has no app source; open in an app directory")?
            .as_ref()
            .map_err(Clone::clone)
    }

    fn selected_node(
        &mut self,
        target: Option<&Target>,
        held: Option<&(Vec<String>, Place)>,
    ) -> Result<Selection, String> {
        while self.engine.run() != exact_engine_api::Verdict::Idle {}
        self.absorb(None);
        let scene = self.engine.scene();
        let (keys, place) = if let Some(target) = target {
            let mut candidates = scene.iter().filter(|node| target.matches(node));
            let picked = match (candidates.next(), candidates.next()) {
                (None, _) => {
                    return Ok(Selection::Absent {
                        reason: Absence::NotMounted,
                    })
                }
                (Some(_), Some(_)) => {
                    return Ok(Selection::Absent {
                        reason: Absence::Ambiguous,
                    })
                }
                (Some(picked), None) => picked,
            };
            let node = picked
                .node
                .ok_or("no engine node; open a development build")?;
            let (file, site) = self.site_of(node)?;
            let keys = picked
                .keys
                .clone()
                .ok_or("the selected node has no row keys; reopen the app")?;
            (keys, Place::at(file, &site))
        } else {
            held.expect("a current read carries a declaration").clone()
        };
        let mut sites = std::collections::BTreeMap::new();
        let matching: Vec<_> = scene
            .iter()
            .filter(|node| {
                node.keys.as_ref() == Some(&keys)
                    && sites
                        .entry(node.site)
                        .or_insert_with(|| {
                            let (file, site) = self.site_of(node.node?).ok()?;
                            Some(Place::at(file, &site))
                        })
                        .as_ref()
                        == Some(&place)
            })
            .collect();
        let picked = match self.authored_node(&matching)? {
            Ok(node) => node.clone(),
            Err(reason) => return Ok(Selection::Absent { reason }),
        };
        let node = picked
            .node
            .ok_or("no engine node; open a development build")?;
        let (file, site) = self.site_of(node)?;
        let revision = self.authored()?.revision().to_owned();
        Selection::from_read(
            Ok(Found {
                node: picked,
                file,
                site,
                source_revision: revision,
                identity: None,
            }),
            self.seen.presented,
        )
    }
    /// Several rows of one declaration can be emitted together, as with button shorthand.
    /// A generated descendant represents its closest matching authored ancestor.
    fn authored_node<'a>(
        &self,
        matching: &[&'a exact_engine_api::Mounted],
    ) -> Result<Result<&'a exact_engine_api::Mounted, Absence>, String> {
        match matching {
            [] => return Ok(Err(Absence::NotMounted)),
            [node] => return Ok(Ok(node)),
            _ => {}
        }
        let Some(tables) = self.engine.resolved()? else {
            return Ok(Err(Absence::Ambiguous));
        };
        let ids: std::collections::HashSet<_> =
            matching.iter().filter_map(|node| node.node).collect();
        let mut nested = std::collections::HashSet::new();
        for item in tables.items {
            let node = item.node.node;
            if ids.contains(&node) || nested.contains(&node) {
                nested.extend(item.children);
            }
        }
        let mut roots = matching
            .iter()
            .copied()
            .filter(|node| node.node.is_some_and(|n| !nested.contains(&n)));
        Ok(match (roots.next(), roots.next()) {
            (Some(one), None) => Ok(one),
            _ => Err(Absence::Ambiguous),
        })
    }

    pub(super) fn read_selected(
        &mut self,
        expected: &PresentedNode,
        property: Option<&str>,
    ) -> Result<exact_session_host::Answered, String> {
        use exact_session_host::Answered as Read;
        while self.engine.run() != exact_engine_api::Verdict::Idle {}
        self.absorb(None);
        if self.seen.presented != expected.presented
            || self.authored()?.revision() != expected.source_revision
        {
            return Err(
                "the presentation changed while reading the selection; read it again".into(),
            );
        }
        if !self
            .engine
            .scene()
            .iter()
            .any(|node| expected.matches(node))
        {
            return Err(
                "the selected node changed while reading it; select a mounted declaration".into(),
            );
        }
        if let Some(property) = property {
            exact_style::style_property(property)?;
            return self
                .engine
                .style_trace(expected.node, property)
                .map(Read::StyleTrace);
        }
        let (file, site) = self.site_of(expected.node)?;
        Ok(Read::Inspected { file, site })
    }

    pub(super) fn published_site(
        &mut self,
        target: String,
    ) -> Result<(String, exact_engine_api::Site, String), String> {
        let result = (|| {
            let Ok(Answered::Node(Some(node))) = self.engine.sync(Question::Find {
                test_id: target.clone(),
            }) else {
                return Err(format!(
                    "no node has test id `{target}`; inspect a mounted test id"
                ));
            };
            let (file, site) = self.site_of(node)?;
            Ok((file, site, self.authored()?.revision().into()))
        })();
        self.absorb(None);
        result
    }

    fn site_of(&mut self, node: u32) -> Result<(String, exact_engine_api::Site), String> {
        let Ok(Answered::Site(site)) = self.engine.sync(Question::Site { node }) else {
            return Err("node has no authored site; open a development build".into());
        };
        let Ok(Answered::Texts(files)) = self.engine.sync(Question::Sources) else {
            return Err("source lookup refused; open a development build".into());
        };
        let file = files
            .get(site.source.file as usize)
            .ok_or("the site's source is absent; reopen the app")?
            .clone();
        Ok((file, site))
    }
}
