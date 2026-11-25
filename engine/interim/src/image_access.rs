use super::*;
// The catalogue supplies the closures; the core holds no image scene or observations.
impl<S: Answering> Interim<S> {
    /// The image catalogue reads the kernel, current visits and their route identities.
    pub fn image_read<R>(
        &self,
        read: impl FnOnce(&Kernel, &[(u64, String)], &[(u64, u32)]) -> R,
    ) -> Option<R> {
        self.runner
            .as_ref()
            .map(|r| read(r.kernel(), &self.at.visits, &self.at.routes))
    }
    /// Settle layout before the image catalogue publishes its companion scene.
    pub fn image_layout<R>(
        &mut self,
        read: impl FnOnce(&Kernel, &[(u64, String)], &[(u64, u32)]) -> R,
    ) -> Result<R, String> {
        self.layout()?;
        self.image_read(read)
            .ok_or_else(|| "open the image app before taking its scene".into())
    }
    /// Settle the image catalogue and read the engine's facts from that publication.
    pub fn image_scene<R>(&mut self, read: impl FnOnce(&Kernel, &Self) -> R) -> Result<R, String> {
        self.layout()?;
        self.image_read(|kernel, _, _| read(kernel, self))
            .ok_or_else(|| "open the image app before taking its scene".into())
    }

    pub fn scene_facts(&self) -> Facts<'_> {
        self.at.scene_facts()
    }
    #[cfg(debug_assertions)]
    #[doc(hidden)]
    pub fn seed_input_admission(&mut self, seed: exact_scene::InputSeed) {
        self.at.input_seed = seed;
    }
    /// Apply validated natural dimensions inside the engine's commit boundary.
    pub fn image_turn(
        &mut self,
        cause: Cause,
        act: impl FnOnce(&mut Kernel) -> Verdict,
    ) -> Verdict {
        if matches!(&cause, Cause::ClockFired(_)) {
            return Verdict::AppRefused;
        }
        let cause = cause.map_firing(|_| unreachable!("an image input is not a clock firing"));
        self.turn(cause, |e| {
            e.runner
                .as_mut()
                .map_or(Verdict::Ended, |r| act(r.kernel_mut()))
        })
    }
}

impl Ledger {
    #[inline(always)]
    pub(super) fn scene_facts(&self) -> Facts<'_> {
        Facts {
            visits: &self.visits,
            routes: &self.routes,
            #[cfg(debug_assertions)]
            input_seed: self.input_seed,
            #[cfg(exact_native)]
            presented: self
                .presented
                .as_ref()
                .map(presented_stack::Selection::fact),
            ..Facts::default()
        }
    }
}

impl<S: Answering> Interim<S> {
    /// Record one scroll resolved by the companion that presented its target.
    pub fn image_scroll(
        &mut self,
        record: Observation,
        value: Vec<u8>,
        offset: f64,
        resolved: bool,
    ) -> Verdict {
        self.turn(Cause::Event(Event::Observed { record, value }), |me| {
            if !resolved {
                return Verdict::Dropped;
            }
            me.input_event(
                Event::Scroll {
                    node: record.node,
                    motion: ScrollMotion::Offset(offset),
                    position: None,
                },
                true,
            )
        })
    }
}
