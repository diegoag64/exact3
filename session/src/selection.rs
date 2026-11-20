//! A selection changes a checkpoint without running an app turn.
use super::{Mount, State};
use crate::{Carries, Provenance, Resolved};
use exact_engine_api::{Answered, Question};
use exact_session_host::selection::{Absence, Candidate, Found, Query, Selection};

struct Edit {
    after: (usize, usize),
    digest: u64,
    mount: Option<Mount>,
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

    pub(super) fn current(&self) -> Option<&Mount> {
        self.0.last().and_then(|edit| edit.mount.as_ref())
    }

    pub(super) fn push(&mut self, after: (usize, usize), mount: Option<Mount>) {
        let prior = self.0.last().map_or(0, |edit| edit.digest);
        let digest = crate::digest(prior, format!("{after:?} {mount:?}").as_bytes());
        self.0.push(Edit {
            after,
            digest,
            mount,
        });
    }

    pub(super) fn through(&self, at: (usize, usize)) -> usize {
        self.0.partition_point(|edit| edit.after <= at)
    }

    pub(super) fn includes(&self, at: (usize, usize), count: usize) -> bool {
        let before = self.0.partition_point(|edit| edit.after < at);
        (before..=self.through(at)).contains(&count)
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
    pub(super) fn select(&mut self, query: Query) -> Result<Selection, String> {
        let current = self.selection.current();
        let selected = match query.candidate(current) {
            Some(candidate) => self.selected_node(&candidate)?,
            None => Selection::unselected(),
        };
        if let Some(change) = query.change(&selected, self.selection.current()) {
            self.selection
                .push((self.journal.len(), self.between.len()), change);
        }
        Ok(selected)
    }

    fn selected_node(&mut self, candidate: &Candidate) -> Result<Selection, String> {
        while self.engine.run() != exact_engine_api::Verdict::Idle {}
        self.absorb(None);
        let scene = self.engine.scene();
        let picked = {
            let mut matched = scene.iter().filter(|node| candidate.matches(node));
            match (matched.next(), matched.next()) {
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
                (Some(node), None) => node.clone(),
            }
        };
        if matches!(candidate, Candidate::Target(_))
            && scene.iter().any(|other| {
                other.node != picked.node && other.site == picked.site && other.keys == picked.keys
            })
        {
            return Ok(Selection::Absent {
                reason: Absence::Ambiguous,
            });
        }
        let node = picked
            .node
            .ok_or("no engine node; open a development build")?;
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
        let revision = self
            .source_revision
            .as_ref()
            .ok_or("the engine has no app source; open in an app directory")?
            .as_ref()
            .map_err(Clone::clone)?;
        Selection::from_read(
            Ok(Found {
                node: picked,
                file,
                site,
                source_revision: revision.clone(),
            }),
            self.seen.presented,
        )
    }
}
