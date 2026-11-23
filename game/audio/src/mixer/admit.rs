//! What the mixer takes: a batch of one history's stream, checked whole before any
//! of it is taken, so nothing it was given can jam it or panic it.

use super::{Clock, Mixer};
use crate::command::tick_length;
use crate::voice::{step, Prepared};
use crate::{AudioCommand, AudioKind, Batch, BusId, Fault, Play, Refused, VoiceState, LIMIT};
use exact_game_core::math::{Quat, Vec3};

/// How far back a seeded mixer protects the sequences it took.
const AGE: u64 = 64;

impl Mixer {
    /// Takes a batch of the stream, to be applied at its commands' instants.
    ///
    /// A command whose sequence the mixer has taken is dropped, so a command pushed
    /// again, however long after, is taken once. A batch of a new history begins
    /// with [`AudioKind::History`] at sequence zero: every sound of the history
    /// before fades out at the cursor, its queue is dropped, the listener is at the
    /// origin, and the new history's ticks count from the cursor at its tick rate.
    ///
    /// Refused, taking nothing: a batch at another sample rate; of a history older
    /// than the one that plays; of a new history that does not begin with `History`;
    /// at another tick rate than its history's; with sequences missing before it;
    /// or with a command the mixer cannot play: an offset past its tick, a `History`
    /// anywhere else, an unregistered sound or bus, a place or a listener that is
    /// not finite, a voice's gain or pitch outside 0 up to 256, or a one-shot of
    /// samples at a pitch too low to move through them.
    pub fn push(&mut self, batch: &Batch) -> Result<(), Refused> {
        let begins = self.clock.history != Some(batch.history);
        let expected = if begins { 0 } else { self.clock.expected };
        let aged = self.fault(Fault::AgeOut) && batch.first.saturating_add(AGE) < expected;
        let taken = if aged { 0 } else { expected }.saturating_sub(batch.first);
        let skip = taken.min(batch.commands.len() as u64) as usize;
        self.admit(batch, begins, skip)?;
        self.pending.drain(..self.taken);
        self.taken = 0;
        self.repeated += skip as u32;
        if begins {
            self.begin(batch);
        }
        let commands = batch.commands.iter().enumerate();
        for (i, command) in commands.skip(skip.max(begins as usize)) {
            let mut command = *command;
            match &mut command.kind {
                AudioKind::Listener { rotation, .. } => *rotation = rotation.normalize(),
                AudioKind::Rebuild if !self.fault(Fault::RebuildKeepsQueued) => {
                    let at = command.at;
                    self.pending.retain(|(_, c)| !(look(&c.kind) && c.at > at));
                }
                _ => {}
            }
            self.pending.push((batch.first + i as u64, command));
        }
        let end = batch.first + batch.commands.len() as u64;
        self.clock.expected = self.clock.expected.max(end);
        self.pending.sort_by_key(|(_, c)| (c.at, c.offset));
        Ok(())
    }

    fn admit(&self, batch: &Batch, begins: bool, skip: usize) -> Result<(), Refused> {
        let (rate, hz, history, first) = (batch.rate, batch.hz, batch.history, batch.first);
        let (mine, now) = (self.rate, self.clock.history);
        let (ticks, taken) = (self.clock.hz, self.clock.expected);
        let head = batch.commands.first();
        let opens = first == 0 && head.is_some_and(|c| c.kind == AudioKind::History);
        let why = if rate != mine {
            format!("the batch is at {rate} Hz, the mixer at {mine}: make the stream at its rate")
        } else if hz == 0 || hz > rate {
            format!("a tick rate is from 1 to the sample rate, not {hz}")
        } else if begins && !opens {
            format!("history {history} is not {now:?}: a history's first batch begins `History`")
        } else if begins && now.is_some_and(|now| history < now) {
            format!("history {history} is older than {now:?}: a new history's number is greater")
        } else if !begins && hz != ticks {
            format!("history {history} ticks at {ticks}, not {hz}: a new rate is a new history")
        } else if !begins && first > taken {
            format!("the batch begins at sequence {first}, past {taken}: a batch is missing")
        } else {
            let mut commands = batch.commands.iter().enumerate().skip(skip);
            return commands.try_for_each(|(i, c)| self.check(c, rate, hz, begins && i == 0));
        };
        Err(Refused(why))
    }

    fn check(&self, c: &AudioCommand, rate: u32, hz: u32, opens: bool) -> Result<(), Refused> {
        let (length, offset) = (tick_length(c.at, rate, hz), c.offset);
        let past = offset as u128 >= length && !self.fault(Fault::AcceptAnyOffset);
        let unbounded = self.fault(Fault::Unbounded);
        let r = |rotation: &Quat| [rotation.x, rotation.y, rotation.z, rotation.w];
        let why = match &c.kind {
            _ if past => format!(
                "an offset is under its tick's {length} samples, not {offset}: stamp a later tick"
            ),
            AudioKind::History if !opens => {
                "a `History` is the first command of its history's first batch".into()
            }
            AudioKind::Play { play, .. } => return self.shot(play),
            AudioKind::Start { voice, .. } | AudioKind::Change { voice, .. } => {
                return self.voice(voice, unbounded)
            }
            AudioKind::BusGain { bus, .. } => return self.bus(*bus).map(drop),
            AudioKind::Listener { position, rotation }
                if !finite(*position)
                    || !(unbounded || r(rotation).iter().all(|x| x.is_finite())) =>
            {
                format!("a listener is finite, not at {position:?} turned {rotation:?}")
            }
            _ => return Ok(()),
        };
        Err(Refused(why))
    }

    fn shot(&self, play: &Play) -> Result<(), Refused> {
        let (sound, _) = self.route(play.sound, play.bus)?;
        let (_, name, source) = &self.sounds[sound];
        let pitch = play.pitch.to_f32();
        let stuck = matches!(source, Prepared::Samples { ratio, .. } if step(pitch, *ratio) == 0);
        if stuck && !self.fault(Fault::AcceptStuckShot) {
            let why =
                format!("the one-shot `{name}` at pitch {pitch} never moves: raise its pitch");
            return Err(Refused(why));
        }
        placed(play.place)
    }

    fn voice(&self, voice: &VoiceState, unbounded: bool) -> Result<(), Refused> {
        self.route(voice.sound, voice.bus)?;
        let (g, p) = (voice.gain, voice.pitch);
        let ends = [g.value, g.target, p.value, p.target];
        if !(unbounded || ends.iter().all(|x| (0.0..LIMIT).contains(x))) {
            let why = format!("a voice's gain and pitch are from 0 up to 256: {voice:?}");
            return Err(Refused(why));
        }
        placed(voice.place)
    }

    /// Ends the history the mixer plays at its cursor, and begins the batch's.
    fn begin(&mut self, batch: &Batch) {
        self.pending.clear();
        self.fade_all(self.cursor);
        (self.rebuilding, self.listener) = (false, (Vec3::ZERO, Quat::IDENTITY));
        let origin = batch.commands[0].at.0;
        self.clock = Clock {
            history: Some(batch.history),
            hz: batch.hz,
            origin,
            sample: self.cursor,
            next: origin,
            expected: 1,
        };
        if self.fault(Fault::RampTakesNewTick) {
            let length = self.ramp();
            self.buses.iter_mut().for_each(|b| b.ramp.length = length);
        }
    }

    pub(super) fn bus(&self, bus: BusId) -> Result<usize, Refused> {
        let found = self.buses.iter().position(|b| b.id == bus);
        found.ok_or_else(|| Refused(format!("the bus {:#018x} {UNKNOWN}bus`", bus.0)))
    }
}

pub(super) const UNKNOWN: &str = "is not registered: add it with `Audio::";

fn finite(v: Vec3) -> bool {
    [v.x, v.y, v.z].iter().all(|x| x.is_finite())
}

fn placed(place: Option<Vec3>) -> Result<(), Refused> {
    match place {
        Some(v) if !finite(v) => Err(Refused(format!("a place is finite, not {v:?}"))),
        _ => Ok(()),
    }
}

/// A command the looks made: what a rebuild makes void after its tick.
fn look(kind: &AudioKind) -> bool {
    matches!(
        kind,
        AudioKind::Start { .. }
            | AudioKind::Change { .. }
            | AudioKind::Stop { .. }
            | AudioKind::Listener { .. }
            | AudioKind::Rebuild
    )
}
