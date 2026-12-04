//! Event-to-channel feedback coverage map for agent polish verification (LLP 1183.015 A3).
//!
//! Tracks emitted gameplay events by tick alongside observed response channels
//! (`AudioCue`, `LookDelta`, `HudDelta`, `CameraDelta`), reporting any gameplay
//! event that went unanswered within a declared tick window.

use exact_game_core::Tick;
use std::collections::BTreeMap;

/// A perceptible response channel a gameplay event can trigger.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FeedbackChannel {
    AudioCue,
    LookDelta,
    HudDelta,
    CameraDelta,
}

/// One recorded gameplay event occurrence and the channels that answered it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventCoverage {
    pub event: String,
    pub tick: Tick,
    pub answered_by: Vec<FeedbackChannel>,
}

/// Missing feedback for a gameplay event under a required policy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnansweredEvent {
    pub event: String,
    pub tick: Tick,
    pub missing: Vec<FeedbackChannel>,
}

/// Accumulates gameplay events and response observations across a scenario run.
#[derive(Clone, Debug, Default)]
pub struct FeedbackCoverage {
    events: Vec<(Tick, String)>,
    responses: Vec<(Tick, FeedbackChannel)>,
}

impl FeedbackCoverage {
    pub fn new() -> Self {
        Self::default()
    }

    /// Records a gameplay event emitted at `tick`.
    pub fn record_event(&mut self, tick: Tick, event: impl Into<String>) {
        self.events.push((tick, event.into()));
    }

    /// Records an observed feedback response on `channel` at `tick`.
    pub fn record_response(&mut self, tick: Tick, channel: FeedbackChannel) {
        self.responses.push((tick, channel));
    }

    /// Builds the event-by-channel coverage list using `window_ticks` lookahead.
    pub fn report(&self, window_ticks: u64) -> Vec<EventCoverage> {
        let mut out = Vec::with_capacity(self.events.len());
        for (tick, event) in &self.events {
            let end = Tick(tick.0.saturating_add(window_ticks));
            let mut answered = Vec::new();
            for (r_tick, ch) in &self.responses {
                if *r_tick >= *tick && *r_tick <= end && !answered.contains(ch) {
                    answered.push(*ch);
                }
            }
            answered.sort();
            out.push(EventCoverage {
                event: event.clone(),
                tick: *tick,
                answered_by: answered,
            });
        }
        out
    }

    /// Checks that every recorded event receives at least the channels required by
    /// `policy` (map of event name -> required channels; `"*"` acts as a fallback
    /// default requiring any listed channels for every unlisted event).
    pub fn check(
        &self,
        window_ticks: u64,
        policy: &BTreeMap<String, Vec<FeedbackChannel>>,
    ) -> Result<Vec<EventCoverage>, Vec<UnansweredEvent>> {
        let report = self.report(window_ticks);
        let default_req = policy.get("*");
        let mut gaps = Vec::new();
        for item in &report {
            let required = policy.get(&item.event).or(default_req);
            if let Some(req) = required {
                let missing: Vec<FeedbackChannel> = req
                    .iter()
                    .copied()
                    .filter(|ch| !item.answered_by.contains(ch))
                    .collect();
                if !missing.is_empty() {
                    gaps.push(UnansweredEvent {
                        event: item.event.clone(),
                        tick: item.tick,
                        missing,
                    });
                }
            }
        }
        if gaps.is_empty() {
            Ok(report)
        } else {
            Err(gaps)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catches_seeded_silent_gameplay_event() {
        let mut cov = FeedbackCoverage::new();
        cov.record_event(Tick(10), "water_plant");
        cov.record_response(Tick(10), FeedbackChannel::LookDelta);
        cov.record_response(Tick(11), FeedbackChannel::AudioCue);

        cov.record_event(Tick(30), "harvest");
        cov.record_response(Tick(31), FeedbackChannel::HudDelta);
        // Seeded gap: harvest emitted no AudioCue within 3 ticks.

        let mut policy = BTreeMap::new();
        policy.insert(
            "water_plant".into(),
            vec![FeedbackChannel::LookDelta, FeedbackChannel::AudioCue],
        );
        policy.insert(
            "harvest".into(),
            vec![FeedbackChannel::HudDelta, FeedbackChannel::AudioCue],
        );

        let gaps = cov.check(3, &policy).unwrap_err();
        assert_eq!(gaps.len(), 1);
        assert_eq!(gaps[0].event, "harvest");
        assert_eq!(gaps[0].tick, Tick(30));
        assert_eq!(gaps[0].missing, vec![FeedbackChannel::AudioCue]);
    }
}
