use super::*;

impl Runner {
    pub(super) fn rollback(&mut self, ticks: u64, inputs: &[RollbackInput]) -> Result<(), String> {
        if inputs.iter().any(|input| input.after >= ticks)
            || inputs.windows(2).any(|pair| pair[0].after > pair[1].after)
        {
            return Err(
                "rollback inputs must be ordered within its ticks; fix their offsets".into(),
            );
        }
        let checkpoint = self.sim.checkpoint();
        let kept: Vec<_> = self.views.iter().map(View::keep).collect();
        let mut uninterrupted = checkpoint.open();
        uninterrupted.hold_confirmation();
        let mut uninterrupted_delivery = Delivery::new(uninterrupted.lifetime());
        let mut speculative_delivery = Delivery::new(self.sim.lifetime());
        let start = self.sim.tick();
        let events_at = |offset: u64| {
            inputs
                .iter()
                .filter(move |input| input.after == offset)
                .map(move |input| InputEvent {
                    at: Tick(start.0.wrapping_add(offset)),
                    player: input.player,
                    kind: input.kind.clone(),
                })
        };
        #[cfg(debug_assertions)]
        let mut expected = if self.fault == Some(ScenarioFault::RollbackCapacityUnchecked) {
            Vec::with_capacity(ticks as usize)
        } else {
            reserved(ticks)?
        };
        #[cfg(not(debug_assertions))]
        let mut expected = reserved(ticks)?;
        let mut left = Vec::new();
        let speculative: Result<(), String> = (|| {
            for offset in 0..ticks {
                for event in events_at(offset) {
                    self.sim
                        .input(event.clone())
                        .map_err(|error| error.to_string())?;
                    uninterrupted
                        .input(event)
                        .map_err(|error| error.to_string())?;
                }
                self.advance_one(false, false)?;
                if !self
                    .sim
                    .deliver(&mut speculative_delivery, Policy::Live)
                    .map_err(|error| error.to_string())?
                    .is_empty()
                {
                    return Err("speculative rollback output left before confirmation".into());
                }
                uninterrupted.step(1);
                uninterrupted
                    .confirm(Tick(uninterrupted.tick().0 - 1))
                    .map_err(|error| error.to_string())?;
                left.extend(
                    uninterrupted
                        .deliver(&mut uninterrupted_delivery, Policy::Live)
                        .map_err(|error| error.to_string())?,
                );
                expected.push((
                    self.sim.tick(),
                    self.sim.hash(),
                    self.sim.emitted_digest(),
                    self.sim.save(),
                ));
            }
            Ok(())
        })();
        self.sim
            .restore(&checkpoint)
            .map_err(|error| error.to_string())?;
        for (view, kept) in self.views.iter_mut().zip(kept) {
            #[cfg(debug_assertions)]
            if self.fault == Some(ScenarioFault::DropKeptView) {
                continue;
            }
            view.put_back(&self.sim, kept).map_err(str::to_owned)?;
        }
        self.refresh_picture();
        self.samples.clear();
        speculative?;
        let mut restored = Vec::new();
        for (offset, (tick, hash, emitted, save)) in expected.into_iter().enumerate() {
            #[cfg(debug_assertions)]
            let skip = self.fault == Some(ScenarioFault::SkipRollbackInput);
            #[cfg(not(debug_assertions))]
            let skip = false;
            if !skip {
                for event in events_at(offset as u64) {
                    self.sim
                        .input(event.clone())
                        .map_err(|error| error.to_string())?;
                    if let Some(reference) = &mut self.reference {
                        reference.input(event).map_err(|error| error.to_string())?;
                    }
                }
            }
            self.advance_one(true, true)?;
            if self.sim.hash() != hash || self.sim.emitted_digest() != emitted {
                let difference = first_difference(&save, &self.sim.save())
                    .map_err(|error| error.to_string())?
                    .map(|difference| difference.describe(&self.registration))
                    .unwrap_or_else(|| "emitted output differs".to_owned());
                return Err(format!(
                    "rollback diverged at tick {}: first difference: {difference}",
                    tick.0
                ));
            }
            restored.extend(
                self.sim
                    .deliver(&mut self.delivery, Policy::Live)
                    .map_err(|error| error.to_string())?,
            );
        }
        #[cfg(debug_assertions)]
        if self.fault == Some(ScenarioFault::DoubleFirstCueDropSecond) {
            let cues: Vec<_> = restored
                .iter()
                .enumerate()
                .filter_map(|(index, value)| matches!(value, Outbound::Cue(_)).then_some(index))
                .collect();
            if cues.len() >= 2 {
                restored[cues[1]] = restored[cues[0]].clone();
            }
        }
        if restored != left {
            return Err(format!(
                "rollback delivery differs from uninterrupted output: expected {left:?}; saw {restored:?}"
            ));
        }
        let second = self
            .sim
            .deliver(&mut self.delivery, Policy::Live)
            .map_err(|error| error.to_string())?;
        if !second.is_empty() {
            return Err(format!(
                "rollback delivered output twice: second delivery {second:?}"
            ));
        }
        self.journal.extend(
            restored
                .into_iter()
                .map(|outbound| journal_entry(&self.cue_names, outbound)),
        );
        Ok(())
    }
}

fn reserved<T>(ticks: u64) -> Result<Vec<T>, String> {
    let capacity = usize::try_from(ticks).map_err(|_| {
        "rollback count does not fit this host; use a smaller rollback count".to_owned()
    })?;
    let mut rows = Vec::new();
    rows.try_reserve_exact(capacity).map_err(|_| {
        "rollback count cannot be held by this host; use a smaller rollback count".to_owned()
    })?;
    Ok(rows)
}
