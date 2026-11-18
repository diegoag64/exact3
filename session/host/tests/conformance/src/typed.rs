//! A typed edit's round trip on the notes app (LLP 1172.025 A2a), taken after the token's
//! and before the relaunch, so the replay carries it.
//!
//! Both sides open the not-found page, whose column authors `gap=8`, and read the gap it
//! presents. The host is sent an edit of that gap and the reference takes the same edit.
//! Then the host presents the reference's gap, which is not the gap before; the app's
//! source is as it was, since the source is the session's; a value of the wrong type is
//! refused as the session refuses it and changes neither revisions nor requests. `Kept` keeps the outstanding
//! requests. Back then returns both to the note, whose typed draft must be the reference's
//! under either answer. A host that states it refuses `set-style` is recorded as refusing
//! it, and the round trip as not reached.
use super::*;

const NODE: &str = "not-found";
const PROPERTY: &str = "gap";
const STEP: &str = "typed round trip";

fn edit(value: &str) -> Record {
    let (test_id, property, value) = (NODE.into(), PROPERTY.into(), value.into());
    Record::SetStyle {
        test_id,
        property,
        value,
    }
}

fn gap() -> Record {
    let (test_id, property) = (NODE.into(), "row_gap".into());
    Record::Style { test_id, property }
}

impl<H: Host> Run<'_, '_, H> {
    /// The gap the host presents; `None` where it refuses to say.
    fn host_gap(&mut self) -> Option<Option<String>> {
        match self.send(gap()) {
            Ok(Answered::Style(value)) => Some(value),
            _ if self.refuses(&gap()) => None,
            other => Some(Some(format!("{other:?}"))),
        }
    }

    /// The gap the reference's engine resolves, read without presenting.
    fn reference_gap(&self) -> Option<String> {
        let (test_id, property) = (NODE.into(), "row_gap".into());
        match self.said(Op::Style { test_id, property }) {
            Said::Style(Ok(value)) => value,
            other => Some(format!("{other:?}")),
        }
    }

    fn gaps(&mut self) {
        let (host, reference) = (self.host_gap(), self.reference_gap());
        if host.as_ref().is_some_and(|h| *h != reference) {
            self.fail("gap", host, reference);
        }
    }

    /// The round trip, or why it was not reached. `Err` is the check unable to run it.
    pub(crate) fn typed_trip(
        &mut self,
        app: &Path,
        unreached: &mut Vec<Unreached>,
    ) -> Result<(), String> {
        if self.stopped.is_some() {
            let last = unreached.last_mut().expect("a stop is reported");
            last.steps.push(STEP.into());
            return Ok(());
        }
        if self.refuses(&edit("16")) {
            self.step = STEP.into();
            let _ = self.send(edit("16"));
            let (verb, steps) = ("set-style", vec![STEP.into()]);
            unreached.push(Unreached { verb, steps });
            return Ok(());
        }
        let source = || std::fs::read(app.join("app.contract")).ok();
        let file = source();
        self.step = format!("{STEP}: open");
        self.act(Act::Send(Record::Open("/nowhere".into())), None);
        self.observe(&[]);
        let before = self.reference_gap();
        if before.as_deref() != Some("8px") {
            return Err(format!(
                "apps/notes: `{NODE}` presents {before:?}, not an 8px gap"
            ));
        }
        self.gaps();
        let held = self.requests();
        let previously_issued = self.hosted.last().cloned();

        self.step = format!("{STEP}: a value of the wrong type");
        let unchanged = self.at;
        match self.send(edit("red")) {
            Err(d) if d.id == "session.refused" => {}
            other => self.fail("refused", other, "refused as the session refuses it"),
        }
        if self.at != unchanged || self.requests() != held {
            let after = (self.at, self.requests());
            self.fail("refused edit changed state", after, (unchanged, &held));
        }

        self.step = format!("{STEP}: edit");
        let applied_before = self.at.applied;
        let answered = self.send(edit("16"));
        let (test_id, property, value) = (NODE.into(), PROPERTY.into(), "16".into());
        let said = self.said(Op::SetStyle {
            test_id,
            property,
            value,
        });
        let Said::StyleSet(Ok(_)) = said else {
            return Err(format!("the reference refused the typed edit: {said:?}"));
        };
        self.journal.push(Act::Send(edit("16")));
        let applied = match answered {
            Ok(Answered::StyleSet(applied)) => {
                self.edits.push(applied);
                Some(applied)
            }
            other => {
                self.fail("edit", other, "the edit applied, and how");
                None
            }
        };
        // The reference takes the edit by replay, which presents nothing new, so its
        // revisions bound no host's here: a kept edit publishes at least one revision, and a
        // replayed one restarts them.
        self.reference_present();
        if applied == Some(Applied::Kept) && self.at.applied <= applied_before {
            let want = "a kept edit publishes a revision";
            self.fail("revisions", format!("applied {}", self.at.applied), want);
        }
        (self.stepped, self.referenced_stepped) = (self.at.applied, self.referenced);
        self.observe(&[]);
        if self.reference_gap() == before {
            return Err(format!(
                "the reference's gap did not change from {before:?}"
            ));
        }
        self.gaps();
        if source() != file {
            self.fail("file", "the app's source changed", "the source as it was");
        }
        if applied == Some(Applied::Kept) && self.requests() != held {
            let host = self.requests();
            self.fail("kept", host, format!("kept, so still {held:?}"));
        }

        // The session's own engine deliberately keeps its capability identity across reopens.
        if applied == Some(Applied::Replayed)
            && self.host.about().host != exact_session_host::ENGINE
        {
            self.step = format!("{STEP}: old capability");
            let mut previous: Vec<_> = held.iter().flatten().map(|work| &work.capability).collect();
            if previous.is_empty() {
                previous.extend(previously_issued.iter());
            }
            self.refuse_old_capabilities(
                previous,
                &Completion::Failed {
                    kind: FailureKind::Network,
                    message: "typed edit completion".into(),
                },
            );
        }

        self.step = format!("{STEP}: back to the draft");
        self.act(Act::Send(Record::Back), None);
        self.observe(&[]);
        Ok(())
    }
}
