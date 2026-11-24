use crate::{
    capsule::{error, schema},
    fault, Capsule, Error, Recorder,
};
use exact_game_core::{
    Checkpoint, Content, Delivery, Game, Identity, LoadError, Outbound, Policy, Sim, Tick,
};
use std::collections::BTreeMap;

/// Playback retains validated checkpoints at 64-tick boundaries.
pub const CHECKPOINT_INTERVAL: u64 = 64;
#[derive(Default)]
pub(crate) struct OpenOptions {
    pub source: Option<Content>,
    pub starts: Vec<(u64, u64)>,
    #[cfg(test)]
    pub fault: crate::Fault,
    #[cfg(test)]
    pub shape_fault: u8,
}

/// Runs a capsule's recorded input without trusting its recorded hashes and
/// records the observed run. A divergence search can compare the two capsules.
pub fn replay_recording<G: Game>(capsule: &Capsule, identity: Identity) -> Result<Capsule, Error> {
    let mut replay = Replay::open::<G>(capsule, identity)?;
    let mut recorder = Recorder::start(&replay.sim, 1);
    while replay.sim.tick() < capsule.end_tick() {
        let record = capsule.record(replay.sim.tick());
        for frame in record.frames {
            for event in frame.events() {
                replay.sim.input(event.clone()).map_err(error)?;
            }
        }
        replay.sim.step(1);
        recorder.observe(&replay.sim)?;
    }
    Ok(recorder.finish())
}

/// Playback owns its mutations. A backward seek opens a new history; a new
/// Delivery receives captured, undelivered output once, including earlier ticks.
pub struct Replay {
    pub(crate) capsule: Capsule,
    sim: Sim,
    checkpoints: BTreeMap<Tick, Checkpoint>,
    load: fn(&[u8], Option<&Content>) -> Result<Sim, LoadError>,
    source: Option<Content>,
    pub(crate) ticks_stepped: u64,
    pub(crate) ticks_folded: u64,
    halted: Option<Error>,
    good: Checkpoint,
    #[cfg(test)]
    pub(crate) fault: crate::Fault,
}
impl Replay {
    /// Refuses the running build's identity, schema, input shape, chance or rate
    /// mismatch, and every invalid argument payload, before loading any state.
    pub fn open<G: Game>(capsule: &Capsule, identity: Identity) -> Result<Self, Error> {
        Self::open_options::<G>(capsule, identity, OpenOptions::default())
    }
    /// Opens a supplied recording with a retained source for checkpoint reloads.
    /// Refuses missing content; `starts` applies only to a recording without a starting save.
    pub fn open_with<G: Game>(
        capsule: &Capsule,
        identity: Identity,
        source: &Content,
        starts: &[(u64, u64)],
    ) -> Result<Self, Error> {
        Self::open_options::<G>(
            capsule,
            identity,
            OpenOptions {
                source: Some(source.clone()),
                starts: starts.to_vec(),
                #[cfg(test)]
                fault: crate::Fault::None,
                #[cfg(test)]
                shape_fault: 0,
            },
        )
    }
    pub(crate) fn open_options<G: Game>(
        capsule: &Capsule,
        identity: Identity,
        _options: OpenOptions,
    ) -> Result<Self, Error> {
        let h = &capsule.header;
        let d = Sim::describe::<G>();
        if h.identity != identity && !fault!(_options, IgnoreIdentity) {
            return Err(error(
                "capsule identity differs from the running build; use the recorded build",
            ));
        }
        if h.schema != schema(&d) && !fault!(_options, IgnoreSchema) {
            return Err(error("capsule schema differs; use the recorded schema"));
        }
        if !fault!(_options, IgnoreShapes) {
            #[cfg(test)]
            let mode = _options.shape_fault;
            #[cfg(not(test))]
            let mode = 0;
            input_shapes(&h.input_shapes, &d.input_shapes, mode)?;
        }
        if h.chance != d.chance && !fault!(_options, IgnoreChance) {
            return Err(error("capsule chance id differs; use the recorded mix"));
        }
        if h.tick_rate != d.tick_rate && !fault!(_options, IgnoreRate) {
            return Err(error("capsule rate differs; use the recorded registration"));
        }
        let args = exact_game_data::decode::<G::Args>(&h.initial_arguments).map_err(error)?;
        for bytes in capsule
            .starting_save
            .iter()
            .chain(capsule.checkpoints.values())
        {
            let saved = Sim::inspect(bytes).map_err(error)?;
            if saved.identity != identity && !fault!(_options, IgnoreIdentity) {
                return Err(error(
                    "saved checkpoint identity differs from the running build",
                ));
            }
            if (schema(&saved.description) != h.schema && !fault!(_options, IgnoreSchema))
                || (saved.description.tick_rate != h.tick_rate && !fault!(_options, IgnoreRate))
            {
                return Err(error("saved checkpoint schema or rate differs"));
            }
            if saved.tick == h.start_tick
                && saved.arguments != h.initial_arguments
                && !fault!(_options, IgnoreStartingArguments)
            {
                return Err(error(
                    "starting arguments differ from the header; use the matching starting save",
                ));
            }
            if saved.seed != h.seed || saved.tick < h.start_tick || saved.tick > h.end_tick {
                return Err(error("saved checkpoint seed or tick differs"));
            }
        }
        if fault!(_options, DefaultSetup) {
            let _ = Sim::new::<G>(G::Args::default(), h.seed, identity).map_err(error)?;
        }
        let load = |bytes: &[u8], source: Option<&Content>| match source {
            Some(source) => Sim::load_with::<G>(bytes, source),
            None => Sim::load::<G>(bytes),
        };
        let mut sim = match &capsule.starting_save {
            Some(bytes) => load(bytes, _options.source.as_ref()).map_err(error)?,
            None => match &_options.source {
                Some(source) => {
                    Sim::new_with::<G>(args, h.seed, identity, source, &_options.starts)
                }
                None => Sim::new::<G>(args, h.seed, identity),
            }
            .map_err(error)?,
        };
        if sim.tick() != h.start_tick {
            return Err(error("starting save tick differs"));
        }
        let checkpoints = BTreeMap::from([(sim.tick(), sim.checkpoint())]);
        let good = sim.checkpoint();
        for r in &capsule.records {
            let mut probe = good.open();
            for f in &r.frames {
                f.validate()?;
                for e in f.events() {
                    if !fault!(_options, AcceptArguments) {
                        probe.input(e.clone()).map_err(|e| {
                            error(format!("{} at tick {}: {e}", f.name(), r.tick.0))
                        })?;
                    }
                }
            }
        }

        Ok(Self {
            capsule: capsule.clone(),
            sim,
            checkpoints,
            load,
            source: _options.source,
            ticks_stepped: 0,
            ticks_folded: 0,
            halted: None,
            good,
            #[cfg(test)]
            fault: crate::Fault::None,
        })
    }
    pub fn sim(&self) -> &Sim {
        &self.sim
    }
    pub fn deliver(
        &mut self,
        delivery: &mut Delivery,
        policy: Policy,
    ) -> Result<Vec<Outbound>, Error> {
        if let Some(e) = &self.halted {
            return Err(e.clone());
        }
        self.sim.deliver(delivery, policy).map_err(error)
    }
    fn bounds(&self, target: Tick) -> Result<(), Error> {
        if target < self.capsule.header.start_tick || target > self.capsule.end_tick() {
            return Err(error(format!(
                "tick {} is outside this capsule; choose a recorded boundary",
                target.0
            )));
        }
        Ok(())
    }
    pub fn step_to(&mut self, target: Tick) -> Result<(), Error> {
        if let Some(e) = &self.halted {
            return Err(e.clone());
        }
        if fault!(self, AllowPanic) {
            return self.step_inner(target);
        }
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.step_inner(target))) {
            Ok(result) => {
                if let Err(e) = &result {
                    if !fault!(self, ForgetFailure) {
                        self.halted = Some(e.clone());
                    }
                }
                result
            }
            Err(_) => {
                let e = error(format!("playback callback panicked at tick {}; seek to a validated checkpoint as a new history", self.sim.tick().0));
                if !fault!(self, KeepPoison) {
                    self.sim = self.good.open();
                }
                self.halted = Some(e.clone());
                Err(e)
            }
        }
    }
    fn step_inner(&mut self, target: Tick) -> Result<(), Error> {
        self.bounds(target)?;
        if target < self.sim.tick() {
            return Err(error("target is before playback; use seek"));
        }
        while self.sim.tick() < target {
            let r = self.capsule.record(self.sim.tick());
            for f in &r.frames {
                for e in f.events() {
                    self.sim.input(e.clone()).map_err(error)?;
                }
            }
            self.sim.step(1);
            self.ticks_stepped += 1;
            if r.hash.is_some_and(|h| h != self.sim.hash())
                || r.emitted.is_some_and(|h| h != self.sim.emitted_digest())
            {
                return Err(error(format!("replay hash or emitted digest differs at tick {}; use the recorded build and inputs", r.tick.0)));
            }
            if r.hash.is_some() {
                self.good = self.sim.checkpoint();
            }
            if r.hash.is_some()
                && (self.sim.tick().0 - self.capsule.header.start_tick.0)
                    .is_multiple_of(CHECKPOINT_INTERVAL)
            {
                self.checkpoints
                    .entry(self.sim.tick())
                    .or_insert_with(|| self.sim.checkpoint());
            }
        }
        Ok(())
    }
    /// Forward seek plays continuously. Backward seek starts a new history from
    /// the nearest retained or recorded checkpoint, retaining its pending output.
    pub fn seek(&mut self, target: Tick) -> Result<(), Error> {
        self.bounds(target)?;
        if self.halted.is_some() || target < self.sim.tick() {
            self.restore_nearest(target)?;
        }
        self.step_to(target)
    }
    fn restore_nearest(&mut self, target: Tick) -> Result<(), Error> {
        let kept = *self
            .checkpoints
            .range(..=target)
            .next_back()
            .expect("start checkpoint")
            .0;
        let saved = self.capsule.checkpoints.range(..=target).next_back();
        if let Some((tick, bytes)) = saved.filter(|(tick, _)| **tick > kept) {
            let mut loaded = (self.load)(bytes, self.source.as_ref()).map_err(error)?;
            let r = self.capsule.record(Tick(tick.0 - 1));
            if r.hash != Some(loaded.hash()) || r.emitted != Some(loaded.emitted_digest()) {
                return Err(error(
                    "checkpoint hash differs; seek to an earlier validated checkpoint",
                ));
            }
            self.checkpoints.insert(*tick, loaded.checkpoint());
            self.sim = loaded;
        } else {
            self.sim = self.checkpoints[&kept].open();
        }
        self.good = self.sim.checkpoint();
        self.halted = None;
        if fault!(self, DropPending) {
            let mut delivery = Delivery::new(self.sim.lifetime());
            self.sim
                .deliver(&mut delivery, Policy::Live)
                .map_err(error)?;
        }
        Ok(())
    }
    pub(crate) fn save_at(&mut self, target: Tick) -> Result<Vec<u8>, Error> {
        self.bounds(target)?;
        if fault!(self, SearchFromStart) {
            self.sim = self.checkpoints[&self.capsule.header.start_tick].open();
        } else {
            self.restore_nearest(target)?;
        }
        self.step_to(target)?;
        Ok(self.sim.save())
    }
    /// A new history with captured output; refuses takeover while playback is halted.
    pub fn take_over(mut self) -> Result<Sim, Error> {
        if let Some(e) = self.halted {
            return Err(e);
        }
        Ok(self.sim.checkpoint().open())
    }
}

fn input_shapes(
    recorded: &[u8],
    current: &exact_game_core::data::Shape,
    _mode: u8,
) -> Result<(), Error> {
    use exact_game_core::data::{Reader, Shape, Writer};
    fn malformed(e: impl std::fmt::Display) -> Error {
        error(format!(
            "capsule input shapes do not decode ({e}); use the recorded build"
        ))
    }
    fn names(r: &mut Reader<'_>) -> Result<Vec<(u64, u32, String)>, Error> {
        let mut names = Vec::new();
        while !r.is_empty() {
            let id = r.u64().map_err(malformed)?;
            for _ in 0..r.count().map_err(malformed)? {
                names.push((
                    id,
                    r.u32().map_err(malformed)?,
                    r.str().map_err(malformed)?.to_owned(),
                ));
            }
        }
        Ok(names)
    }
    fn fields(
        a: &[exact_game_core::data::Field],
        b: &[exact_game_core::data::Field],
        name: &str,
    ) -> Result<(), Error> {
        if a.len() != b.len() || a.iter().zip(b).any(|(a, b)| a.tag != b.tag) {
            return Err(changed(name));
        }
        for (a, b) in a.iter().zip(b) {
            same(&a.shape, &b.shape, name)?;
        }
        Ok(())
    }
    fn changed(name: &str) -> Error {
        error(format!(
            "capsule input shape changes `{name}`; use the recorded build"
        ))
    }
    fn same(a: &Shape, b: &Shape, name: &str) -> Result<(), Error> {
        match (a, b) {
            (Shape::Record(a), Shape::Record(b)) if a.id == b.id => {
                fields(&a.fields, &b.fields, b.name)
            }
            (Shape::Enum(a), Shape::Enum(b)) if a.id == b.id => {
                for v in &a.variants {
                    let current = b
                        .variants
                        .iter()
                        .find(|c| c.tag == v.tag)
                        .ok_or_else(|| changed(b.name))?;
                    fields(&v.fields, &current.fields, current.name)?;
                }
                Ok(())
            }
            (Shape::Seq(a, _), Shape::Seq(b, _)) | (Shape::Option(a), Shape::Option(b)) => {
                same(a, b, name)
            }
            (Shape::Array(a, n), Shape::Array(b, m)) if n == m => same(a, b, name),
            _ if a == b => Ok(()),
            _ => Err(changed(name)),
        }
    }
    let mut r = Reader::new(recorded);
    let saved = Shape::decode(&mut r).map_err(malformed)?;
    let saved_names = names(&mut r)?;
    let mut w = Writer::new();
    current.encode(&mut w);
    crate::events::names(current, &mut w);
    #[cfg(test)]
    if _mode == 1 && recorded != w.as_bytes() {
        return Err(changed("input codec"));
    }
    let bytes = w.into_bytes();
    let mut r = Reader::new(&bytes);
    Shape::decode(&mut r).map_err(malformed)?;
    let current_names = names(&mut r)?;
    for (id, tag, name) in &saved_names {
        match current_names.iter().find(|n| n.0 == *id && n.1 == *tag) {
            Some((_, _, current)) if current == name => {}
            Some(_) => return Err(changed(name)),
            None => {
                return Err(error(format!(
                "capsule input shape has variant {name} this build lacks; use the recorded build"
            )))
            }
        }
    }
    #[cfg(test)]
    if _mode == 2 {
        return saved
            .evolved(current, 0, &mut Default::default())
            .map_err(error);
    }
    same(&saved, current, "InputEvent")
}

#[cfg(test)]
mod content_shapes {
    use super::*;
    use exact_game_core::data::{Shape, Writer};
    fn mutate(shape: &mut Shape, reorder: bool) {
        match shape {
            Shape::Record(r) => {
                if reorder && r.name.ends_with("Ray") {
                    r.fields.swap(0, 1);
                }
                for f in &mut r.fields {
                    mutate(&mut f.shape, reorder);
                }
            }
            Shape::Enum(e) => {
                if !reorder {
                    e.variants.retain(|v| v.name != "Content");
                }
                for v in &mut e.variants {
                    for f in &mut v.fields {
                        mutate(&mut f.shape, reorder);
                    }
                }
            }
            Shape::Seq(s, _) | Shape::Array(s, _) | Shape::Option(s) => mutate(s, reorder),
            _ => {}
        }
    }
    /// A fixture's bytes. It is kept as hexadecimal text: the tree holds no file with a NUL.
    fn unhex(text: &str) -> Vec<u8> {
        let digits: Vec<u8> = text.bytes().filter(u8::is_ascii_hexdigit).collect();
        let byte =
            |pair: &[u8]| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap();
        digits.chunks(2).map(byte).collect()
    }
    fn acceptance(reorder: bool, shape_fault: u8) -> bool {
        let mut capsule = Capsule::decode(&unhex(include_str!(
            "../tests/fixtures/legacy-input.capsule.hex"
        )))
        .unwrap();
        if reorder {
            let mut shape = Sim::describe::<super::legacy_content::Legacy>().input_shapes;
            mutate(&mut shape, true);
            let mut w = Writer::new();
            shape.encode(&mut w);
            crate::events::names(&shape, &mut w);
            capsule.header.input_shapes = w.into_bytes();
            capsule.original = None;
            capsule = Capsule::decode(&capsule.encode()).unwrap();
        }
        let result = Replay::open_options::<super::legacy_content::Legacy>(
            &capsule,
            Identity::default(),
            OpenOptions {
                shape_fault,
                ..Default::default()
            },
        );
        match (reorder, result) {
            (false, Ok(mut replay)) => {
                replay.step_to(Tick(3)).unwrap();
                Some(replay.sim().hash()) == capsule.records.last().unwrap().hash
            }
            (true, Err(error)) => {
                error.0.contains("Ray") && error.0.contains("use the recorded build")
            }
            _ => false,
        }
    }
    #[test]
    fn variant_growth_plays_and_record_reordering_is_refused() {
        assert!(acceptance(false, 0));
        assert!(acceptance(true, 0));
    }
    #[cfg(debug_assertions)]
    #[test]
    fn seeded_shape_comparisons_are_refused() {
        assert!(
            !acceptance(false, 1),
            "byte comparison accepted variant growth"
        );
        assert!(
            !acceptance(true, 2),
            "evolution rejected the reordered payload"
        );
    }
}

#[cfg(test)]
#[path = "../tests/legacy_content.rs"]
mod legacy_content;

#[cfg(test)]
#[path = "../tests/supplied.rs"]
mod supplied;
