use super::*;

impl Runner {
    pub(super) fn record_replay<G: Game>(&mut self) -> Result<usize, String> {
        self.collect()?;
        let capsule = self
            .recorder
            .take()
            .ok_or_else(|| "record/replay was not prepared at the scenario start".to_owned())?
            .finish()
            .map_err(|e| e.to_string())?;
        let size = capsule.encode().len();
        let identity = capsule.header().identity;
        let observed = replay_recording::<G>(&capsule, identity).map_err(|e| e.to_string())?;
        if let Some(divergence) =
            first_divergence::<G>(&capsule, &observed, identity).map_err(|e| e.to_string())?
        {
            let detail = divergence.difference.map_or_else(
                || "recorded input frames differ".to_owned(),
                |difference| difference.describe(&self.registration),
            );
            return Err(format!(
                "replay diverged at tick {}: first difference: {detail}",
                divergence.tick.0
            ));
        }
        let mut replay = Replay::open::<G>(&observed, identity).map_err(|e| e.to_string())?;
        replay
            .step_to(observed.end_tick())
            .map_err(|error| error.to_string())?;
        let mut delivery = Delivery::new(replay.sim().lifetime());
        let replayed = replay
            .deliver(&mut delivery, Policy::Live)
            .map_err(|error| error.to_string())?
            .into_iter()
            .map(|outbound| journal_entry(&self.cue_names, outbound))
            .collect::<Vec<_>>();
        if replayed != self.journal {
            let tick = replayed
                .iter()
                .zip(&self.journal)
                .find_map(|(a, b)| (a != b).then(|| a.tick().0.min(b.tick().0)))
                .or_else(|| {
                    replayed
                        .last()
                        .or(self.journal.last())
                        .map(|entry| entry.tick().0)
                })
                .unwrap_or(0);
            return Err(format!(
                "replay messages or cues differ at tick {tick}; reproduce from the capsule"
            ));
        }
        Ok(size)
    }
}
