use exact_game_core::{
    math::{Lerp, Pose, Vec3},
    Entity, Owner,
};
use exact_game_fx::*;

const LIFE: u32 = 2;
const DEPTH: u16 = 2;
const PHASES: [u8; 4] = [0, 1, 128, 255];

fn pose(x: u64) -> Pose {
    Pose {
        translation: Vec3::new(x as f32, 0.0, 0.0),
        ..Pose::IDENTITY
    }
}
fn sample(tick: u64, x: u64, density: u32, broke: bool) -> Entry {
    Entry {
        tick: Tick(tick),
        source: Tick(tick),
        pose: pose(x),
        density,
        sample: true,
        broke,
    }
}

// The log never evicts a sample. Restores mark abandoned samples inactive.
#[derive(Clone, Default)]
struct Model {
    log: Vec<(Entry, bool)>,
    base: Option<Entry>,
    horizon: u64,
}
impl Model {
    fn samples(&self) -> impl DoubleEndedIterator<Item = Entry> + '_ {
        self.log
            .iter()
            .filter(|(_, active)| *active)
            .map(|(e, _)| *e)
    }
    fn append(&mut self, entry: Entry) {
        if self.samples().next().is_none() {
            self.base = Some(entry);
            self.horizon = entry.tick.0;
        }
        for (old, active) in &mut self.log {
            if old.tick == entry.tick {
                *active = false;
            }
        }
        self.log.push((entry, true));
        self.horizon = self
            .horizon
            .max(entry.tick.0.saturating_sub(u64::from(DEPTH)));
    }
    fn restore(&mut self, tick: Option<u64>) -> Restored {
        let reset = tick.is_none_or(|t| t < self.horizon);
        for (entry, active) in &mut self.log {
            *active &= !reset && tick.is_some_and(|t| entry.tick.0 <= t);
        }
        if reset {
            self.base = None;
            self.horizon = 0;
        }
        if reset {
            Restored::Reset
        } else {
            Restored::Retained
        }
    }
    fn entry(&self, tick: u64) -> Option<Entry> {
        let earlier = self
            .samples()
            .filter(|e| e.tick.0 <= tick)
            .max_by_key(|e| e.tick)?;
        if earlier.tick.0 == tick {
            return Some(earlier);
        }
        let later = self
            .samples()
            .filter(|e| e.tick.0 > tick)
            .min_by_key(|e| e.tick)?;
        let place = if later.broke {
            later.pose
        } else {
            earlier.pose.lerp(
                later.pose,
                (tick - earlier.tick.0) as f32 / (later.tick.0 - earlier.tick.0) as f32,
            )
        };
        Some(Entry {
            tick: Tick(tick),
            source: later.tick,
            pose: place,
            density: later.density,
            sample: false,
            broke: later.broke,
        })
    }
    fn birth(&self, tick: u64, phase: u8, fallback: Entry) -> (Pose, u32) {
        if let Some(base) = self.base.filter(|base| tick < base.tick.0) {
            return (base.pose, base.density);
        }
        let a = self.entry(tick).unwrap_or(fallback);
        let b = self.entry(tick + 1).unwrap_or(Entry {
            broke: false,
            ..fallback
        });
        let place = if b.broke {
            a.pose
        } else {
            a.pose.lerp(b.pose, f32::from(phase) / 256.0)
        };
        (place, a.density)
    }
}

// A separate trail model keeps every accepted point, with no capacity or ring indices.
#[derive(Clone, Default)]
struct TrailModel(Model);
impl TrailModel {
    fn append(&mut self, entry: Entry) -> bool {
        if self.0.samples().next_back().is_some_and(|last| {
            entry.tick <= last.tick
                || (!entry.broke && (entry.pose.translation - last.pose.translation).length() < 1.0)
        }) {
            return false;
        }
        self.0.append(Entry {
            density: 65536,
            ..entry
        });
        true
    }
    fn points(&self) -> Vec<Entry> {
        let all: Vec<_> = self.0.samples().collect();
        all[all.len().saturating_sub(3)..].to_vec()
    }
}

#[derive(Clone, Copy, Debug)]
enum Event {
    Move(u64),
    Same(u64),
    Break,
    Restore(u64),
    Deep,
    Load,
}
#[derive(Clone)]
struct State {
    ring: Ring,
    model: Model,
    trail: TrailPoints,
    trail_model: TrailModel,
    now: u64,
    frontier: u64,
    current: Entry,
}
impl State {
    fn new() -> Self {
        let initial = sample(4, 4, 0, false);
        let mut state = Self {
            ring: Ring::with_depth(LIFE, DEPTH),
            model: Model::default(),
            trail: TrailPoints::with_depth(TrailEffect::points(3).life(LIFE).spacing(1.0), DEPTH),
            trail_model: TrailModel::default(),
            now: 4,
            frontier: 4,
            current: initial,
        };
        state.present(initial);
        state
    }
    fn present(&mut self, entry: Entry) {
        self.ring.sample(
            entry.tick,
            Tick(self.now),
            entry.pose,
            entry.density,
            entry.broke,
        );
        self.model.append(entry);
        assert_eq!(
            self.trail.sample(entry.tick, entry.pose, entry.broke),
            self.trail_model.append(entry)
        );
        self.now = entry.tick.0;
        self.frontier = self.frontier.max(self.now);
        self.current = entry;
    }
    fn events(&self) -> Vec<Event> {
        let mut events = vec![
            Event::Move(0),
            Event::Move(1),
            Event::Move(3),
            Event::Move(11),
            Event::Same(0),
            Event::Same(1),
            Event::Same(3),
            Event::Same(11),
            Event::Break,
            Event::Load,
        ];
        if self.model.horizon > 0 {
            events.push(Event::Deep);
        }
        events.extend((self.model.horizon..=self.frontier).map(Event::Restore));
        events
    }
    fn apply(&mut self, event: Event) {
        match event {
            Event::Move(delta) | Event::Same(delta) => {
                let tick = self.now + delta;
                let entry = if matches!(event, Event::Same(_)) {
                    let previous = self
                        .model
                        .samples()
                        .max_by_key(|e| e.tick)
                        .unwrap_or(self.current);
                    Entry {
                        tick: Tick(tick),
                        source: Tick(tick),
                        broke: false,
                        ..previous
                    }
                } else {
                    sample(tick, tick + 2, 65536 - self.current.density, false)
                };
                self.present(entry);
            }
            Event::Break => {
                self.present(sample(self.now + 3, self.now + 10, 65536, true));
            }
            Event::Restore(_) | Event::Deep
                if !matches!(event, Event::Deep) || self.model.horizon > 0 =>
            {
                let tick = if let Event::Restore(tick) = event {
                    tick
                } else {
                    self.model.horizon - 1
                };
                let restored = self.model.restore(Some(tick));
                assert_eq!(self.ring.restore(Some(Tick(tick))), restored);
                if restored == Restored::Reset {
                    self.frontier = tick;
                }
                assert_eq!(
                    self.trail.restore(Some(Tick(tick))),
                    self.trail_model.0.restore(Some(tick))
                );
                self.now = tick;
            }
            Event::Load | Event::Deep | Event::Restore(_) => {
                self.frontier = self.now;
                assert_eq!(self.ring.restore(None), self.model.restore(None));
                assert_eq!(self.trail.restore(None), self.trail_model.0.restore(None));
            }
        }
    }
    fn check(&self, effect: &Compiled, path: &[Event]) {
        assert_eq!(
            self.ring.earliest_restore(),
            Tick(self.model.horizon),
            "horizon: {path:?}"
        );
        assert_eq!(
            self.trail.earliest_restore(),
            Tick(self.trail_model.0.horizon),
            "trail horizon: {path:?}"
        );
        assert_eq!(
            self.trail.points().copied().collect::<Vec<_>>(),
            self.trail_model.points(),
            "trail points: {path:?}"
        );
        for (base, model) in [
            (self.ring.base(), &self.model),
            (self.trail.base(), &self.trail_model.0),
        ] {
            let expected = model
                .base
                .filter(|e| model.horizon <= e.tick.0 + u64::from(LIFE));
            assert_eq!(base.copied(), expected, "base: {path:?}");
        }
        let latest = self
            .model
            .log
            .iter()
            .map(|(e, _)| e.tick.0)
            .max()
            .unwrap_or(0);
        for tick in 0..=latest {
            if let Some(actual) = self.ring.entry(Tick(tick)) {
                assert_eq!(
                    Some(*actual),
                    self.model.entry(tick),
                    "entry {tick}: {path:?}"
                );
            }
        }
        let owner = Owner::Entity(Entity {
            index: 1,
            generation: 0,
        });
        for read_phase in PHASES {
            let read_tick = self.now.saturating_sub(1);
            let read_steps = read_tick * 256 + u64::from(read_phase);
            for birth in read_tick.saturating_sub(u64::from(LIFE))..=read_tick {
                for phase in PHASES {
                    let born_steps = birth * 256 + u64::from(phase);
                    if born_steps > read_steps || read_steps - born_steps >= u64::from(LIFE) * 256 {
                        continue;
                    }
                    let look = Emit::burst(Id(0))
                        .at(Tick(birth))
                        .phase(phase)
                        .density(self.current.density as f32 / 65536.0);
                    let particles = Particles {
                        effect,
                        look: &look.now,
                        owner: &owner,
                        pose: self.current.pose,
                        ring: Some(&self.ring),
                        dimensions: 3,
                    };
                    let actual = particles
                        .at(
                            0,
                            Time {
                                tick: Tick(read_tick),
                                phase: read_phase,
                            },
                        )
                        .unwrap()
                        .map(|p| p.position);
                    let (place, density) = self.model.birth(birth, phase, self.current);
                    assert_eq!(
                        self.ring.birth(
                            Tick(birth),
                            phase,
                            self.current.pose,
                            self.current.density
                        ),
                        (place, density),
                        "birth ({birth},{phase}): {path:?}"
                    );
                    let expected = (density == 65536).then_some(place.translation);
                    assert_eq!(actual, expected, "particle birth=({birth},{phase}) read=({read_tick},{read_phase}): {path:?}");
                }
            }
        }
    }
}
fn explore(
    state: &State,
    remaining: usize,
    effect: &Compiled,
    path: &mut Vec<Event>,
    sequences: &mut u64,
) {
    if remaining == 0 {
        return;
    }
    for event in state.events() {
        path.push(event);
        let mut next = state.clone();
        next.apply(event);
        next.check(effect, path);
        *sequences += 1;
        explore(&next, remaining - 1, effect, path, sequences);
        path.pop();
    }
}
fn exhaustive(length: usize) {
    let table = Table::build(
        &[Named::new(
            "model",
            Effect::burst(1).life(LIFE).world().definition(),
        )],
        60,
        1,
    )
    .unwrap();
    let start = std::time::Instant::now();
    let mut sequences = 0;
    explore(
        &State::new(),
        length,
        table.effect(Id(0)).unwrap(),
        &mut Vec::new(),
        &mut sequences,
    );
    eprintln!(
        "model length={length} sequences={sequences} elapsed={:?}",
        start.elapsed()
    );
}
#[test]
fn ring_and_trail_model_smoke() {
    exhaustive(2);
}
#[test]
#[ignore = "exhaustive history model; run explicitly"]
fn every_host_history_through_six_events() {
    exhaustive(6);
}

fn sequence(events: &[Event]) {
    let table = Table::build(
        &[Named::new(
            "model",
            Effect::burst(1).life(LIFE).world().definition(),
        )],
        60,
        1,
    )
    .unwrap();
    let mut state = State::new();
    for (i, &event) in events.iter().enumerate() {
        state.apply(event);
        state.check(table.effect(Id(0)).unwrap(), &events[..=i]);
    }
}
#[test]
fn unchanged_sample_advances_the_reachable_horizon() {
    sequence(&[Event::Move(0), Event::Same(3)]);
}
#[test]
fn replacing_a_sample_rebuilds_its_bracketed_line() {
    sequence(&[Event::Move(3), Event::Move(0)]);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_models_refuse_lost_samples_breaks_loads_and_trail_restores() {
    for (events, trail_fault) in [
        (vec![Event::Same(3)], false),
        (vec![Event::Move(3), Event::Move(0)], false),
        (vec![Event::Break], false),
        (vec![Event::Move(3), Event::Load], false),
        (vec![Event::Move(1), Event::Restore(4)], true),
    ] {
        sequence(&events);
        let refused = std::panic::catch_unwind(|| {
            let table = Table::build(
                &[Named::new(
                    "model",
                    Effect::burst(1).life(LIFE).world().definition(),
                )],
                60,
                1,
            )
            .unwrap();
            let mut state = State::new();
            for (i, &event) in events.iter().enumerate() {
                let before = state.clone();
                state.apply(event);
                if i + 1 == events.len() {
                    if trail_fault {
                        state.trail = before.trail;
                    } else {
                        state.ring = before.ring;
                    }
                }
                state.check(table.effect(Id(0)).unwrap(), &events[..=i]);
            }
        });
        assert!(
            refused.is_err(),
            "model accepted the seeded history: {events:?}"
        );
    }
}
