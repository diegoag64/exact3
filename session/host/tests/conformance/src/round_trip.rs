//! A token edit's round trip on the notes app (LLP 1172.025 A2a), taken after the slice and
//! before the relaunch, so the replay carries it.
//!
//! The colour `title-1` presents is read on both sides; the host is sent an edit of the
//! token it resolves through, and the reference takes the same edit. Then the host's colour
//! is the reference's, which is not the colour before; its URL, texts and requests are the
//! reference's; its applied revision advanced as an engine's does; a host that says it kept
//! its state still holds the capabilities it had released; and the app's design file is as
//! it was, since the file is the session's. An unknown token and a value of the wrong kind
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
        let held = self.capabilities();

        self.step = "round trip: edit".into();
        let answered = self.send(edit(TOKEN, VALUE));
        let (name, value) = (TOKEN.into(), VALUE.into());
        let Said::Answered(_) = self.said(Op::Sync(Question::SetToken { name, value })) else {
            return Err(format!("the reference refused `{TOKEN}` = {VALUE}"));
        };
        self.journal.push(Act::Send(edit(TOKEN, VALUE)));
        let applied = match answered {
            Ok(Answered::TokenSet(applied)) => Some(applied),
            other => {
                self.fail("edit", other, "the edit applied, and how");
                None
            }
        };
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
        if applied == Some(Applied::Kept) && self.capabilities() != held {
            let host = format!("{:?}", self.capabilities());
            self.fail("kept", host, format!("kept, so still {held:?}"));
        }

        for (step, name, value) in REFUSED {
            self.step = step.into();
            let answered = self.send(edit(name, value));
            let (name, value) = (name.into(), value.into());
            let Said::Verdict(_) = self.said(Op::Sync(Question::SetToken { name, value })) else {
                return Err(format!("the reference took the edit at `{step}`"));
            };
            match answered {
                Err(d) if d.id == "session.refused" => {}
                other => self.fail("refused", other, "refused as the engine refuses it"),
            }
            self.observe(&[]);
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

    /// The capabilities of the requests the host holds outstanding, in order.
    fn capabilities(&mut self) -> Option<Vec<Cap>> {
        let work = self.requests()?;
        Some(work.into_iter().map(|w| w.capability).collect())
    }
}
