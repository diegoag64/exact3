//! A token edit's round trip on the notes app (LLP 1172.025 A2a), taken after the slice and
//! before the relaunch, so the replay carries it.
//!
//! The colour `title-1` presents is read on both sides; the host is sent an edit of the
//! token it resolves through, and the reference takes the same edit. Then the host's colour
//! is the reference's, which is not the colour before; its URL, texts and requests are the
//! reference's. `Kept` advances revisions and keeps capabilities; `Replayed` restarts
//! revisions, mints capabilities, refuses the old ones and accepts the new ones. A separate
//! relaunch and replay on the edited design must reproduce its revisions. The design file
//! is as it was, since the file is the session's. An unknown token and a value of the wrong kind
//! are each refused as the engine refuses them (`session.refused`) and change nothing. The
//! relaunch then comes back without the edit, and the replay reaches it again.
use super::*;

/// The node whose colour is read, and what it resolves through.
pub(crate) const NODE: &str = "title-1";
const PROPERTY: &str = "text_color";
const TOKEN: &str = "note.ink";
/// Spelled otherwise than the engine resolves it, so a host that answers the colour from
/// the edit it was sent, and not from what it presents, is seen.
const VALUE: &str = "#B91C1C";
const REFUSED: [(&str, &str, &str); 2] = [
    ("round trip: an unknown token", "note.nowhere", "#000000"),
    ("round trip: a value of the wrong kind", TOKEN, "12px"),
];

pub(crate) fn style() -> Record {
    let (test_id, property) = (NODE.into(), PROPERTY.into());
    Record::Style { test_id, property }
}

fn edit(name: &str, value: &str) -> Record {
    let (name, value) = (name.into(), value.into());
    Record::SetToken { name, value }
}

impl<H: Host> Run<'_, '_, H> {
    /// The round trip, or why it was not reached. `Err` is the check unable to run it.
    pub(crate) fn round_trip(
        &mut self,
        app: &Path,
        unreached: &mut Vec<Unreached>,
    ) -> Result<(), String> {
        let name = "round trip".to_string();
        if self.stopped.is_some() {
            unreached
                .last_mut()
                .expect("a stop is reported")
                .steps
                .push(name);
            return Ok(());
        }
        if self.refuses(&edit(TOKEN, VALUE)) {
            self.step = name.clone();
            let _ = self.send(edit(TOKEN, VALUE));
            let (verb, steps) = ("set-token", vec![name]);
            unreached.push(Unreached { verb, steps });
            return Ok(());
        }
        let design = || std::fs::read(app.join("app.forma")).ok();
        let file = design();
        self.step = "round trip: read".into();
        let before = self.reference_style();
        let unseen = "apps/notes: no `title-1` presents a colour after the slice";
        before.as_ref().ok_or(unseen)?;
        let host = self.style();
        if host.as_ref().is_some_and(|h| *h != before) {
            self.fail("style", host, &before);
        }
        let held = self.requests();
        let journal = self.journal.clone();

        self.step = "round trip: edit".into();
        let answered = self.send(edit(TOKEN, VALUE));
        let (name, value) = (TOKEN.into(), VALUE.into());
        let Said::Answered(_) = self.said(Op::Sync(Question::SetToken { name, value })) else {
            return Err(format!("the reference refused `{TOKEN}` = {VALUE}"));
        };
        self.journal.push(Act::Send(edit(TOKEN, VALUE)));
        let applied = match answered {
            Ok(Answered::TokenSet(applied)) => {
                self.edits.push(applied);
                Some(applied)
            }
            other => {
                self.fail("edit", other, "the edit applied, and how");
                None
            }
        };
        if applied == Some(Applied::Replayed) {
            // A fresh launch's revisions are compared below, not subtracted from the old app's.
            self.reference_present();
            self.stepped = self.at.applied;
            self.referenced_stepped = self.referenced;
        }
        self.observe(&[]);
        if self.reference_style() == before {
            return Err(format!(
                "the reference's colour did not change from {before:?}"
            ));
        }
        if design() != file {
            self.fail(
                "file",
                "the app's design file changed",
                "the file as it was",
            );
        }
        if applied == Some(Applied::Kept) && self.requests() != held {
            let host = self.requests();
            self.fail("kept", host, format!("kept, so still {held:?}"));
        }
        if applied == Some(Applied::Replayed) {
            self.replayed(&journal, held.as_deref());
        }

        for (step, name, value) in REFUSED {
            self.step = step.into();
            let before = (self.seen(), self.at, self.requests());
            let answered = self.send(edit(name, value));
            match self.reference.call(Op::Sync(Question::SetToken {
                name: name.into(),
                value: value.into(),
            })) {
                Ok(Said::Verdict(Verdict::AppRefused)) => {}
                Err(refused)
                    if refused.code == exact_session::api::Code::EditRefused
                        && refused.message.contains(name) => {}
                other => {
                    return Err(format!(
                        "the reference did not refuse the edit at `{step}`: {other:?}"
                    ))
                }
            }
            match answered {
                Err(d) if d.id == "session.refused" => {}
                other => self.fail("refused", other, "refused as the engine refuses it"),
            }
            self.observe(&[]);
            let after = (self.seen(), self.at, self.requests());
            if after != before {
                self.fail("refused edit changed state", after, before);
            }
            if design() != file {
                self.fail(
                    "file",
                    "the app's design file changed",
                    "the file as it was",
                );
            }
        }
        Ok(())
    }

    pub(crate) fn refuse_old_capabilities<'a>(
        &mut self,
        previous: impl IntoIterator<Item = &'a Cap>,
        completion: &Completion,
    ) {
        let edited = (self.seen(), self.at);
        let fresh = self.requests();
        for old in previous {
            if fresh
                .as_ref()
                .is_some_and(|ws| ws.iter().any(|w| w.capability == *old))
            {
                self.fail("new capability", old, "newly minted after replay");
            }
            let verdict = self.send(Record::Reply {
                capability: old.clone(),
                reply: completion.clone(),
            });
            if !matches!(
                verdict,
                Ok(Answered::Replied(
                    Verdict::WrongSession | Verdict::StaleGeneration | Verdict::UnknownCapability
                ))
            ) {
                self.fail(
                    "old capability",
                    verdict,
                    "WrongSession, StaleGeneration or UnknownCapability",
                );
            }
        }
        if (self.seen(), self.at) != edited {
            let after = (self.seen(), self.at);
            self.fail("old capability changed state", after, &edited);
        }
    }

    /// Verify a replayed token edit on its fresh launch and after a new completion.
    fn replayed(&mut self, journal: &[Act], held: Option<&[Work<Cap>]>) {
        let edited = (self.seen(), self.at);
        let completion = Completion::Failed {
            kind: FailureKind::Network,
            message: "token edit completion".into(),
        };
        let previous = held
            .into_iter()
            .flatten()
            .map(|request| &request.capability);
        self.refuse_old_capabilities(previous, &completion);
        self.step = "round trip: new capability".into();
        let Said::Work(reference) = self.said(Op::Outstanding) else {
            unreachable!()
        };
        let hosted = self.requests().unwrap_or_default();
        if reference.is_empty() {
            self.fail(
                "new capability",
                "no outstanding request",
                "a completion to exercise",
            );
        }
        let mut completions = vec![];
        for (host, reference) in hosted.iter().zip(reference) {
            let host = self.send(Record::Reply {
                capability: host.capability.clone(),
                reply: completion.clone(),
            });
            let ticket = reference.capability.ticket;
            let reference = self.said(Op::Answer {
                capability: reference.capability,
                reply: completion.clone(),
            });
            if !matches!(host, Ok(Answered::Replied(Verdict::Accepted))) {
                self.fail("new capability", host, "Accepted");
            }
            assert!(matches!(reference, Said::Verdict(Verdict::Accepted)));
            let act = Act::Reply(ticket, completion.clone());
            self.journal.push(act.clone());
            completions.push(act);
        }
        self.observe(&[]);
        let completed = (self.seen(), self.at);

        self.step = "round trip: replayed revisions".into();
        if self.refuses(&Record::Relaunch) {
            self.fail(
                "replayed revisions",
                "reopen refused",
                "a relaunch and replay to compare",
            );
            return;
        }
        let _ = self.send(Record::Relaunch);
        self.hosted.clear();
        // Open boots the engine. The edit rebuilds that fresh launch with the new design;
        // the rest of the journal then runs on it.
        self.replay(&journal[..1]);
        let _ = self.send(edit(TOKEN, VALUE));
        self.hosted.clear();
        self.requests();
        self.replay(&journal[1..]);
        let reproduced = (self.seen(), self.at);
        if edited.1 != reproduced.1 {
            self.fail("replayed revisions", edited.1, reproduced.1);
        }
        for what in edited.0.differs(&reproduced.0) {
            self.fail(what, &edited.0, &reproduced.0);
        }
        self.replay(&completions);
        let reproduced = (self.seen(), self.at);
        if completed != reproduced {
            self.fail("replayed completion", reproduced, completed);
        }
        let _ = self.send(Record::Cancelled);
        self.stepped = self.at.applied;
    }
}
