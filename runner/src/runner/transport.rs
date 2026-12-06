//! A `sequence` in the runner's commits and clock (LLP 1125 D2–D5): the
//! gate step reads each sequence's gate, key and `play` arguments over the
//! commit's settled state, inside its rollback; the transport takes them
//! once the commit stands, so a refused commit changes nothing that sounds.
//! Its own wakes (a fill, the count-in's end) run no action and make no
//! commit; its end runs `ended=` as a timer runs; and what `exactTransport`
//! answers is published by a commit of its own, as an answer's `then` is.
//! A clock in's deliveries (LLP 1125 D9) come through `midi_input`.

use super::*;
use crate::transport::{Answer, Out, Seen, SOURCE};

type TransportStood = fn(
    &mut crate::transport::Transport,
    &Plan,
    &mut Out<'_>,
    f64,
    bool,
    Vec<Seen>,
    &mut Vec<String>,
);
type TransportFollow = fn(
    &mut crate::transport::Transport,
    &Plan,
    &mut Out<'_>,
    f64,
    bool,
    &[(f64, Vec<u8>)],
    &mut Vec<String>,
);

/// The musical protocol operations, without runner or interpreter entry points.
pub struct TransportLinks {
    stood: TransportStood,
    suspend: fn(&mut crate::transport::Transport, &Plan, &mut Out<'_>, f64, &mut Vec<String>),
    wake: fn(&mut crate::transport::Transport, &Plan, &mut Out<'_>, f64, bool, &mut Vec<String>),
    follow: TransportFollow,
    end: fn(
        &mut crate::transport::Transport,
        &Plan,
        &mut crate::midi::Midi,
        f64,
        &mut Vec<String>,
    ) -> Option<ActionsId>,
    answer: fn(&crate::transport::Transport) -> Answer,
    publish: fn(&mut crate::transport::Transport),
}
impl TransportLinks {
    /// The copied sequence implementation, linked only through this record.
    pub const LINKED: Self = Self {
        stood: crate::transport::Transport::stood,
        suspend: crate::transport::Transport::suspend,
        wake: crate::transport::Transport::wake,
        follow: crate::transport::Transport::follow,
        end: crate::transport::Transport::end,
        answer: crate::transport::Transport::answer,
        publish: crate::transport::Transport::publish,
    };
}
impl<D: DataSource> Runner<D> {
    fn transport_parts(&self) -> Option<&'static TransportLinks> {
        #[cfg(debug_assertions)]
        if !self.ids.work.sites.is_empty() {
            let reads = &self.ids.work.transport_entries;
            reads.set(reads.get() + 1);
        }
        self.links.transport
    }

    /// Read each sequence's gate and, while it holds, its key text and six arguments
    /// for [`Runner::transport_stood`] (LLP 1092 D8). A trap or invalid key refuses the commit.
    pub(super) fn sequence_step(&mut self) -> Result<(), RunnerError> {
        self.transport.pending = None;
        if self.plan.sequences.is_empty() {
            return Ok(());
        }
        let mut seen = Vec::with_capacity(self.plan.sequences.len());
        for row in self.plan.sequences.iter() {
            let on = self.eval(row.gate, &[], &[]).map_err(|e| {
                e.evaluated(|| format!("sequence {:?} gate", self.plan.str(row.name)))
            })? == Value::Bool(true);
            // The open gate let the key and arguments run: its reads are their refusal's too.
            let gated = |e: RunnerError| {
                self.record_projection(row.gate, &self.env(&[], &[]));
                e
            };
            let key = if row.keyed && on {
                let value = self.eval(row.key, &[], &[]).map_err(gated).map_err(|e| {
                    e.evaluated(|| format!("sequence {:?} key", self.plan.str(row.name)))
                })?;
                Some(crate::instance::key_text(&value).ok_or_else(|| {
                    self.record_projection(row.key, &self.env(&[], &[]));
                    gated(RunnerError::TaskKey {
                        task: self.plan.str(row.name).to_string(),
                    })
                })?)
            } else {
                None
            };
            let mut args = Vec::new();
            if on {
                for (k, code) in [
                    row.tracks,
                    row.bpm,
                    row.from,
                    row.count_in,
                    row.clock,
                    row.clock_out,
                ]
                .into_iter()
                .enumerate()
                {
                    args.push(self.eval(code, &[], &[]).map_err(gated).map_err(|e| {
                        e.evaluated(|| {
                            format!("sequence {:?} argument {}", self.plan.str(row.name), k + 1)
                        })
                    })?);
                }
            }
            seen.push(Seen { on, key, args });
        }
        self.transport.pending = Some(seen);
        Ok(())
    }

    /// The commit that read the gates stood: arm, restart, edit or stop.
    /// Apply a background stop (`set_page`) here after the gates, once the commit stands.
    pub(super) fn transport_stood(&mut self) {
        let suspend = std::mem::take(&mut self.transport.suspend);
        let seen = self.transport.pending.take();
        if seen.is_none() && !suspend {
            return;
        }
        let Some(part) = self.transport_parts() else {
            return;
        };
        let before = (part.answer)(&self.transport);
        let (now, live) = (self.now_ms, self.clock_live());
        let mut lines = Vec::new();
        let mut out = Out {
            sounds: &mut self.sounds,
            midi: &mut self.midi,
        };
        if let Some(seen) = seen {
            (part.stood)(
                &mut self.transport,
                &self.plan,
                &mut out,
                now,
                live,
                seen,
                &mut lines,
            );
        }
        if suspend {
            (part.suspend)(&mut self.transport, &self.plan, &mut out, now, &mut lines);
        }
        self.transport_said(lines, before);
    }

    /// Journal what the transport said, and answer `exactTransport` again
    /// when what it answers changed.
    fn transport_said(&mut self, mut lines: Vec<String>, before: Answer) {
        self.sounds.settle(&mut lines);
        lines.into_iter().for_each(|l| self.log(l));
        let part = self
            .transport_parts()
            .expect("transport link admitted before loading the plan");
        (part.publish)(&mut self.transport);
        if !self.transport.readers.is_empty() && (part.answer)(&self.transport) != before {
            self.transport.answer_due = self.transport.answer_due.min(self.now_ms);
        }
    }

    /// Its own wake at `at` (a fill, the count-in's end): no action, no
    /// commit, no receipt.
    pub(super) fn transport_wake(&mut self, at: f64) {
        let Some(part) = self.transport_parts() else {
            return;
        };
        let before = (part.answer)(&self.transport);
        let live = self.clock_live();
        let mut lines = Vec::new();
        let mut out = Out {
            sounds: &mut self.sounds,
            midi: &mut self.midi,
        };
        (part.wake)(
            &mut self.transport,
            &self.plan,
            &mut out,
            at,
            live,
            &mut lines,
        );
        self.transport_said(lines, before);
    }

    /// One delivery's clock messages from the followed input (LLP 1125 D9),
    /// `(stamp, bytes)` each in arrival order: no action, no commit.
    pub(super) fn transport_clock(&mut self, msgs: &[(f64, Vec<u8>)]) {
        let Some(part) = self.transport_parts() else {
            return;
        };
        let before = (part.answer)(&self.transport);
        let (now, live) = (self.now_ms, self.clock_live());
        let mut lines = Vec::new();
        let mut out = Out {
            sounds: &mut self.sounds,
            midi: &mut self.midi,
        };
        (part.follow)(
            &mut self.transport,
            &self.plan,
            &mut out,
            now,
            live,
            msgs,
            &mut lines,
        );
        self.transport_said(lines, before);
    }

    /// The last finite track ended at the clock's time: the `ended=`
    /// action, if any, to run as a timer's.
    pub(super) fn transport_end(&mut self) -> Option<ActionsId> {
        let part = self.transport_parts()?;
        let before = (part.answer)(&self.transport);
        let mut lines = Vec::new();
        let now = self.now_ms;
        let action = (part.end)(
            &mut self.transport,
            &self.plan,
            &mut self.midi,
            now,
            &mut lines,
        );
        self.transport_said(lines, before);
        action
    }

    /// The transport record, for `state.transport` and a test.
    pub fn transport(&self) -> &crate::transport::Transport {
        &self.transport
    }

    /// `exactTransport()`'s answer, by the declared fields.
    pub(super) fn transport_answer(&self, i: usize) -> Result<Value, DataError> {
        let row = self.resource_row(i);
        if row.args.len > 0 {
            return Err(DataError::BadArguments(format!(
                "{SOURCE} takes no arguments"
            )));
        }
        let ty = self.plan.type_(row.ty);
        if ty.kind != exact_plan::TypeKind::Record {
            return Err(DataError::Unavailable(format!(
                "{SOURCE} answers a record; this one is declared `{}`",
                self.plan.str(ty.name)
            )));
        }
        let part = self.transport_parts().ok_or_else(|| {
            DataError::Unavailable(
                "missing transport link; supply it before loading the plan".into(),
            )
        })?;
        let answer = (part.answer)(&self.transport);
        let mut fields = Vec::with_capacity(ty.fields.len as usize);
        for f in ty.fields.iter() {
            let name = self.plan.str(self.plan.field(f).name);
            fields.push(answer.field(name).ok_or_else(|| {
                DataError::Unavailable(format!("{SOURCE} has no field `{name}`"))
            })?);
        }
        Ok(Value::record(fields))
    }

    /// The voice table (LLP 1096 D5), for `state.sounds` and a test.
    pub fn sounds(&self) -> &crate::sound::Sounds {
        &self.sounds
    }

    /// What the output plays since the last take: a `Play` per new voice,
    /// an `End` per voice whose end changed (LLP 1096 D5; LLP 1125 D3), and a
    /// sequence's timed haptics (LLP 1125 D3).
    pub fn take_sounds(&mut self) -> Vec<crate::sound::SoundOp> {
        self.sounds.take()
    }

    /// End every live voice before this runner is replaced (a dev reload,
    /// LLP 1096 D5); the host drains `take_sounds` before the restart.
    pub fn end_sounds(&mut self) {
        // The host's time now, not the last commit's: what its output has
        // handed since is handed here too, so no note-off it needs is taken
        // back.
        self.sample();
        let mut lines = Vec::new();
        if !self.plan.sounds.is_empty() {
            self.sounds.reload(self.now_ms, &mut lines);
        }
        // The MIDI queue as at a stop: every note ends (LLP 1125 D4).
        self.midi.reload(self.now_ms, &mut lines);
        lines.into_iter().for_each(|l| self.log(l));
    }
}
