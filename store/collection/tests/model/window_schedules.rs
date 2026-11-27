use super::*;
use crate::{
    generate::{window_steps, WindowStep},
    order::{cut_cmp, LogicalKey},
};
use exact_store_api as store;
use std::collections::BTreeMap;

#[test]
#[ignore = "full anchor regression in the hourly schedules"]
fn generated_window_moved_anchor_regression() {
    map_schedules(135..136, 400);
}

#[test]
#[ignore = "full cut regression in the hourly schedules"]
fn generated_window_hole_cut_regression() {
    map_schedules(8..9, 400);
}

#[test]
fn generated_window_control() {
    map_schedules(3..4, 80);
}

#[test]
#[ignore = "the full generated schedules exceed the blocking selection's budget"]
fn generated_window_64() {
    let distances: std::collections::BTreeSet<_> = (0..64)
        .flat_map(|seed| window_steps(seed, 400))
        .filter_map(|step| match step {
            WindowStep::Demand(pick) if pick & 15 >= 4 => Some((pick >> 4) % 351),
            _ => None,
        })
        .collect();
    assert_eq!(
        distances.len(),
        351,
        "generated demand distances below floor"
    );
    map_schedules(0..64, 400);
    #[cfg(not(target_arch = "wasm32"))]
    sqlite_schedules(0..4, 400);
}

#[test]
#[ignore = "more generated schedules against both stores"]
fn generated_window_hourly() {
    map_schedules(64..192, 400);
    #[cfg(not(target_arch = "wasm32"))]
    sqlite_schedules(0..64, 400);
}

fn map_schedules(seeds: std::ops::Range<u64>, count: usize) {
    for seed in seeds {
        let directories = Directories::default();
        let path = Path::new("generated-window");
        schedule(
            seed,
            count,
            || directories.open(path, 1).unwrap(),
            |store| directories.close(store).unwrap(),
        );
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn sqlite_schedules(seeds: std::ops::Range<u64>, count: usize) {
    use exact_store_sqlite::SqliteDirectory;
    for seed in seeds {
        let dir = tempfile::tempdir().unwrap();
        schedule(
            seed,
            count,
            || SqliteDirectory::open_exclusive(dir.path(), 1).unwrap(),
            |store| SqliteDirectory.close(store).unwrap(),
        );
    }
}

fn schedule<S: Store>(seed: u64, count: usize, open: impl Fn() -> S, close: impl Fn(S)) {
    let mut trace = Trace::new(open());
    trace.apply(std::iter::once(mark(all(), Coverage::Loaded)).chain((0..350).map(put)));
    let mut demand = demand(Anchor::Start);
    if seed % 8 == 0 {
        demand = at_size_cap(seed, &mut trace);
    }
    let mut run = RunSchedule::new(trace, demand);
    let mut accepted = 0;
    let mut compared = 0;
    for (step, action) in window_steps(seed, count).enumerate() {
        let description = format!("{action:?}");
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let run = if let WindowStep::Reopen(pick) = action {
                let demand = run.select_demand(pick);
                let trace = run.reopen(&open, &close);
                RunSchedule::new(trace, demand)
            } else {
                run.step(action);
                run
            };
            run.check();
            run
        }));
        run = result.unwrap_or_else(|failure| {
            eprintln!("window schedule seed {seed}, step {step}, {description}");
            std::panic::resume_unwind(failure)
        });
        accepted += run.accepted;
        compared += run.compared;
        run.accepted = 0;
        run.compared = 0;
    }
    run.credit();
    run.take();
    run.credit();
    assert!(
        accepted >= count / 6,
        "seed {seed} accepted only {accepted} inputs"
    );
    assert!(
        compared >= count / 12,
        "seed {seed} compared only {compared} publications"
    );
    println!(
        "seed {seed}: {count} steps, {accepted} accepted inputs, {compared} compared publications"
    );
    close(run.trace.engine.into_store().into_inner());
}

fn at_size_cap<S: Store>(seed: u64, trace: &mut Trace<S>) -> Demand {
    if seed % 16 == 0 {
        let large = (0..19)
            .map(|index| {
                let mut value = Message::from_row(row(index));
                value.text = "x".repeat(300_000);
                delta(DeltaEdit::Put(value.row()))
            })
            .collect::<Vec<_>>();
        for edits in large.chunks(6) {
            while trace.engine.maintain().unwrap() {}
            trace.apply(edits.iter().cloned());
        }
        let mut demand = demand(Anchor::Start);
        demand.after = 11;
        let first = trace.open(&demand);
        trace.present(&demand, first);
        let mut oversize = demand.clone();
        oversize.after = 16;
        let expected = trace.reference.window(&oversize, [false; 2]).unwrap_err();
        assert_eq!(trace.engine.move_to(trace.lease, oversize), Err(expected));
        while trace.engine.maintain().unwrap() {}
        trace.apply((0..19).map(put));
        trace.engine.close(trace.lease).unwrap();
    }
    let mut demand = demand(Anchor::Start);
    demand.after = 127;
    let first = trace.open(&demand);
    assert!(matches!(&first.changes, Changes::Reset(rows) if rows.len() == 256));
    trace.present(&demand, first);
    trace.engine.close(trace.lease).unwrap();
    demand.after = 6;
    demand
}

#[derive(Clone, Copy)]
enum Publication {
    Open,
    Demand,
    Point,
}

struct Flight {
    receipt: Receipt,
    demand: Demand,
    expected: Answer,
}

struct RunSchedule<S> {
    trace: Trace<S>,
    demand: Demand,
    generation: u64,
    latest: Answer,
    direction: bool,
    limited: bool,
    positions: BTreeMap<LogicalKey, Position>,
    flight: Option<Flight>,
    presented: Option<Answer>,
    captured: Option<Ticket>,
    accepted: usize,
    compared: usize,
}

impl<S: Store> RunSchedule<S> {
    fn new(mut trace: Trace<S>, demand: Demand) -> Self {
        let receipt = trace.open(&demand);
        let latest = snapshot(trace.engine.current(trace.lease).unwrap());
        let mut run = Self {
            trace,
            demand,
            generation: receipt.generation,
            latest,
            direction: true,
            limited: false,
            positions: BTreeMap::new(),
            flight: None,
            presented: None,
            captured: None,
            accepted: 0,
            compared: 0,
        };
        run.received(receipt, Publication::Open);
        run
    }

    fn reopen(self, open: &impl Fn() -> S, close: &impl Fn(S)) -> Trace<S> {
        let Trace {
            engine,
            mut reference,
            head,
            ..
        } = self.trace;
        close(engine.into_store().into_inner());
        reference.reopen(0);
        Trace {
            engine: Engine::new(&SCHEMA, Counted::new(open())).unwrap(),
            reference,
            head,
            lease: 0,
            consumer: Consumer::default(),
        }
    }

    fn select_demand(&self, pick: u32) -> Demand {
        let current = self.latest.anchor.as_ref();
        let distance = ((pick >> 4) % 351) as i32;
        let offset = if pick & 128 == 0 { distance } else { -distance };
        let position = current.map_or(175, index_at) as i32 + offset;
        let anchor = match pick & 15 {
            0 => Anchor::Start,
            1 => Anchor::End,
            2 => Anchor::At(at_row(message(
                &format!("position-{position}"),
                f64::from(position),
            ))),
            3 => Anchor::At(at(342)),
            _ => Anchor::At(at(position.clamp(0, 349) as u32)),
        };
        let mut wanted = demand(anchor);
        wanted.before = (pick >> 18) % 11;
        wanted.after = (pick >> 24) % 11;
        wanted.velocity_rows_per_second = if pick & 256 == 0 { 500.0 } else { -500.0 };
        wanted
    }

    fn step(&mut self, action: WindowStep) {
        match action {
            WindowStep::Demand(pick) => self.move_to(self.select_demand(pick)),
            WindowStep::Reverse => {
                let mut wanted = self.demand.clone();
                wanted.velocity_rows_per_second = if self.direction { -500.0 } else { 500.0 };
                self.move_to(wanted);
            }
            WindowStep::Body(pick) => {
                if let Some(row) = self.pick(pick) {
                    let mut row = row.row;
                    row.fields[4] = Value::Text(format!("edit\0{pick}"));
                    self.apply([delta(DeltaEdit::Put(row))]);
                }
            }
            WindowStep::Insert(pick) => {
                let position = self.place(pick);
                let id = format!("new-{}", self.trace.head + 1);
                self.apply([delta(DeltaEdit::Put(message(&id, position)))]);
            }
            WindowStep::Remove(pick) => {
                if let Some(row) = self.pick(pick) {
                    self.apply([delta(DeltaEdit::Remove(row.at.identity.key))]);
                }
            }
            WindowStep::Relocate(pick) => {
                if let Some(row) = self.pick(pick) {
                    let mut row = row.row;
                    row.fields[2] = Value::Number(self.place(pick >> 2));
                    self.apply([delta(DeltaEdit::Put(row))]);
                }
            }
            WindowStep::DropAnchor => {
                if let Some(anchor) = &self.latest.anchor {
                    self.apply([delta(DeltaEdit::Remove(anchor.identity.key.clone()))]);
                }
            }
            WindowStep::Mark(pick, coverage) => self.apply([mark(self.span(pick), coverage)]),
            WindowStep::Capture(pick) if self.captured.is_none() => {
                self.captured = Some(self.trace.begin(self.span(pick)));
                self.accepted += 1;
            }
            WindowStep::LatePage => {
                if let Some(ticket) = self.captured.take() {
                    let c = SCHEMA.collection(MESSAGES).unwrap();
                    let rows = (0..350)
                        .map(row)
                        .filter(|row| {
                            crate::order::contains(c, &ticket.span, &at_row(row.clone()).position)
                        })
                        .collect();
                    self.apply([delta(DeltaEdit::Replace(Page {
                        ticket,
                        served_position: None,
                        rows,
                    }))]);
                }
            }
            WindowStep::Cancel => {
                if let Some(ticket) = self.captured.take() {
                    let expected = self.trace.reference.cancel(&ticket);
                    assert_eq!(
                        self.trace.engine.source_grant(0).cancel_page(&ticket),
                        expected
                    );
                    self.accepted += usize::from(expected.is_ok());
                }
            }
            WindowStep::Reclaim => {
                self.trace.engine.reclaim().unwrap();
            }
            WindowStep::Take => self.take(),
            WindowStep::Credit => self.credit(),
            WindowStep::Capture(_) => {}
            WindowStep::Reopen(_) => unreachable!(),
        }
    }

    fn pick(&self, pick: u32) -> Option<Presented> {
        let rows = &self.latest.rows;
        if pick % 5 == 0 {
            return self
                .trace
                .reference
                .lookup(MESSAGES, at((pick >> 12) % 350).identity.key)
                .unwrap()
                .cloned();
        }
        let slot = match (pick >> 4) % 4 {
            0 => 0,
            1 => rows.len().saturating_sub(1),
            _ => (pick as usize >> 4) % rows.len().max(1),
        };
        rows.get(slot).cloned()
    }

    fn place(&self, pick: u32) -> f64 {
        let coordinate =
            |row: Option<&Presented>, otherwise| row.map_or(otherwise, |row| index_at(&row.at));
        (match pick % 5 {
            0 => coordinate(self.latest.rows.first(), 0),
            1 => coordinate(self.latest.rows.last(), 350),
            2 => self.latest.anchor.as_ref().map_or(175, index_at),
            _ => (pick >> 4) % 350,
        }) as f64
            + if pick & 128 == 0 { -0.25 } else { 0.25 }
    }

    fn span(&self, pick: u32) -> Span {
        let point = self.place(pick).clamp(0.0, 339.0) as u32;
        Span {
            lo: Cut::Before(at(point).position),
            hi: Cut::After(at(point + 1 + (pick >> 12) % 10).position),
            ..all()
        }
    }

    fn apply(&mut self, deltas: impl IntoIterator<Item = Delta>) {
        let input = batch(self.trace.head + 1, deltas);
        let expected = self.trace.reference.apply(input.clone());
        assert_eq!(self.trace.engine.source_grant(0).apply(&input), expected);
        if matches!(expected, ApplyReply::Accepted(_)) {
            self.trace.head += 1;
            self.accepted += 1;
            for delta in &input.deltas {
                match &delta.edit {
                    DeltaEdit::Put(row) => self.observe_position(row),
                    DeltaEdit::Replace(page) => {
                        for row in &page.rows {
                            self.observe_position(row);
                        }
                    }
                    DeltaEdit::Remove(_) | DeltaEdit::Mark(_) => {}
                }
            }
        } else {
            assert!(
                matches!(expected, ApplyReply::Refused(Refusal::StaleTicket)),
                "{expected:?}"
            );
        }
    }

    fn observe_position(&mut self, row: &Row) {
        let c = SCHEMA.collection(MESSAGES).unwrap();
        let key = at_row(row.clone()).identity.key;
        let Some(row) = self.trace.reference.lookup(MESSAGES, key.clone()).unwrap() else {
            return;
        };
        let key = LogicalKey(key);
        let at = &row.at;
        let cut = Cut::Before(at.position.clone());
        let inside = cut_cmp(c, &self.latest.low.cut, &cut).is_le()
            && cut_cmp(c, &cut, &self.latest.high.cut).is_lt();
        if let Anchor::At(wanted) = &mut self.demand.anchor {
            if wanted.identity == at.identity {
                wanted.position.clone_from(&at.position);
                self.positions.insert(key, at.position.clone());
                return;
            }
        }
        if inside || self.positions.contains_key(&key) {
            self.positions.insert(key, at.position.clone());
        }
    }

    fn move_to(&mut self, mut wanted: Demand) {
        if let Anchor::At(next) = &mut wanted.anchor {
            if let Some(position) = self.positions.get(&LogicalKey(next.identity.key.clone())) {
                next.position.clone_from(position);
            } else if let Anchor::At(old) = &self.demand.anchor {
                if old.identity == next.identity {
                    next.position.clone_from(&old.position);
                }
            }
        }
        let changed = self.demand != wanted;
        let receipt = self.trace.move_to(&wanted);
        if changed {
            self.demand = wanted;
            self.generation += 1;
            self.accepted += 1;
        }
        if let Some(receipt) = receipt {
            self.received(
                receipt,
                if changed {
                    Publication::Demand
                } else {
                    Publication::Point
                },
            );
        }
    }

    fn take(&mut self) {
        if let Some(receipt) = self.trace.take() {
            assert!(
                self.flight.is_none(),
                "a second receipt spent the same credit"
            );
            self.received(receipt, Publication::Point);
        }
    }

    fn credit(&mut self) {
        let superseded = self.flight.take().is_some_and(|flight| {
            if flight.receipt.generation != self.generation {
                return true;
            }
            let next = flight.receipt.next;
            self.trace
                .consumer
                .apply(
                    roundtrip(&flight.receipt),
                    (0, self.trace.lease, self.generation),
                    &flight.demand,
                    next,
                )
                .unwrap();
            self.presented = Some(flight.expected);
            false
        });
        if let Some(receipt) = self
            .trace
            .engine
            .return_credit(self.trace.lease, self.trace.consumer.base())
            .unwrap()
        {
            self.received(
                receipt,
                if superseded {
                    Publication::Demand
                } else {
                    Publication::Point
                },
            );
        }
    }

    fn received(&mut self, receipt: Receipt, publication: Publication) {
        assert!(self.flight.is_none());
        assert_eq!(receipt.generation, self.generation);
        let mut consumer = self.trace.consumer.clone();
        consumer
            .apply(
                roundtrip(&receipt),
                (0, self.trace.lease, self.generation),
                &self.demand,
                receipt.next,
            )
            .unwrap();
        let actual = consumer.answer().unwrap();
        let cold = cold(&self.trace, &self.demand);
        let (expected, clipped) = self
            .trace
            .reference
            .window_with_targets(&self.demand, [false; 2], [None; 2])
            .unwrap();
        compare("cold reference", &cold, &expected);
        let warm = match publication {
            Publication::Demand => self.reused(&cold, actual),
            Publication::Point if self.limited => {
                self.latest.anchor.as_ref().is_some_and(|old_anchor| {
                    let index = self
                        .latest
                        .rows
                        .iter()
                        .position(|row| row.at == *old_anchor)
                        .unwrap();
                    let targets = [
                        open_edge(&self.latest.low).then_some(index),
                        open_edge(&self.latest.high).then_some(self.latest.rows.len() - index - 1),
                    ];
                    let (kept, _) = self
                        .trace
                        .reference
                        .window_with_targets(&self.demand, [false; 2], targets)
                        .unwrap();
                    &kept == actual
                })
            }
            Publication::Point | Publication::Open => false,
        };
        if !warm {
            compare("settled window", actual, &cold);
        }
        self.limited = clipped || warm;
        compare(
            "engine and receipt",
            &snapshot(self.trace.engine.current(self.trace.lease).unwrap()),
            actual,
        );
        self.compared += 1;
        self.direction = self.demand.velocity_rows_per_second >= 0.0;
        self.latest = actual.clone();
        self.flight = Some(Flight {
            receipt,
            demand: self.demand.clone(),
            expected: actual.clone(),
        });
        self.positions = actual
            .rows
            .iter()
            .map(|row| {
                (
                    LogicalKey(row.at.identity.key.clone()),
                    row.at.position.clone(),
                )
            })
            .collect();
        if let (Anchor::At(wanted), Some(at)) = (&mut self.demand.anchor, &actual.anchor) {
            if wanted.identity == at.identity {
                wanted.position.clone_from(&at.position);
            }
        }
    }

    fn reused(&self, cold: &Answer, actual: &Answer) -> bool {
        let Some(anchor) = &cold.anchor else {
            return false;
        };
        let Some(index) = self.latest.rows.iter().position(|row| row.at == *anchor) else {
            return false;
        };
        let forward = self.demand.velocity_rows_per_second >= 0.0;
        let before = self.demand.before as usize;
        let after = self.demand.after as usize;
        if index < before || self.latest.rows.len() <= index + after || forward != self.direction {
            return false;
        }
        let runway = if forward {
            self.latest.rows.len() - index - after - 1
        } else {
            index - before
        };
        let edge = if forward {
            &self.latest.high
        } else {
            &self.latest.low
        };
        let mut warm = self.latest.clone();
        warm.head = cold.head;
        warm.anchor.clone_from(&cold.anchor);
        (runway > 64 || !matches!(edge.state, EdgeState::Loaded | EdgeState::Filling))
            && &warm == actual
    }

    fn check(&self) {
        assert_eq!(
            self.trace
                .engine
                .demand_generation(self.trace.lease)
                .unwrap(),
            self.generation
        );
        assert_eq!(self.trace.consumer.answer(), self.presented.as_ref());
        let mut current = snapshot(self.trace.engine.current(self.trace.lease).unwrap());
        for edge in [&mut current.low, &mut current.high] {
            if edge.state == EdgeState::Filling {
                assert!(self
                    .flight
                    .as_ref()
                    .is_some_and(|flight| flight.receipt.generation != self.generation));
                edge.state = EdgeState::Loaded;
            }
        }
        assert!((self.latest.head..=self.trace.head).contains(&current.head));
        current.head = self.latest.head;
        compare("retained unresolved window", &current, &self.latest);
    }
}

fn open_edge(edge: &Edge) -> bool {
    matches!(edge.state, EdgeState::Loaded | EdgeState::Filling)
}

fn index_at(at: &Located) -> u32 {
    let Value::Number(position) = at.position.order[1] else {
        unreachable!()
    };
    position.clamp(0.0, 350.0) as u32
}

fn compare(about: &str, actual: &Answer, expected: &Answer) {
    assert_eq!(actual.anchor, expected.anchor, "{about} anchor");
    assert_eq!(actual.head, expected.head, "{about} head");
    assert_eq!(
        (&actual.low, &actual.high),
        (&expected.low, &expected.high),
        "{about} edges"
    );
    assert_eq!(actual.rows.len(), expected.rows.len(), "{about} size");
    assert!(
        actual.rows == expected.rows,
        "{about} rows or bodies differ"
    );
}

fn cold<S: Store>(trace: &Trace<S>, demand: &Demand) -> Answer {
    let mut cold = Engine::new(&SCHEMA, Reads(trace.engine.store())).unwrap();
    for ticket in trace.reference.state.tickets.values() {
        cold.source_grant(0)
            .begin_page(ticket.collection, ticket.span.clone())
            .unwrap();
    }
    let receipt = cold.open(demand.clone()).unwrap();
    snapshot(cold.current(receipt.lease).unwrap())
}

struct Reads<'a, S>(&'a S);

impl<S: Store> Store for Reads<'_, S> {
    fn get(&self, key: &[u8]) -> Result<Option<store::Value>, store::Refusal> {
        self.0.get(key)
    }

    fn get_many(&self, keys: &[&[u8]]) -> Result<Vec<Option<store::Value>>, store::Refusal> {
        self.0.get_many(keys)
    }

    fn range(
        &self,
        range: store::Range<'_>,
        visit: &mut dyn FnMut(&[u8], &[u8]) -> bool,
    ) -> Result<(), store::Refusal> {
        self.0.range(range, visit)
    }

    fn maintain(&mut self) -> Result<bool, store::Refusal> {
        unreachable!()
    }
    fn commit(&mut self, _: &store::Batch, _: store::Durability) -> Result<(), store::Refusal> {
        unreachable!()
    }
    fn space(&self) -> Result<store::Space, store::Refusal> {
        self.0.space()
    }
}

#[test]
fn window_point_commit_keeps_warm_targets() {
    let memory = Directories::default();
    let mut trace = Trace::new(memory.open(Path::new("warm-targets"), 1).unwrap());
    trace.apply(std::iter::once(mark(all(), Coverage::Loaded)).chain((0..350).map(put)));
    let mut demand = demand(Anchor::At(at(60)));
    demand.after = 10;
    let first = trace.open(&demand);
    trace.present(&demand, first);
    demand.anchor = Anchor::At(at(80));
    let next = trace.move_to(&demand).unwrap();
    trace.present_quiet_motion(&demand, next);
    let retained = trace.consumer.answer().unwrap().clone();

    let mut body = row(90);
    body.fields[4] = Value::Text("changed".into());
    trace.apply([delta(DeltaEdit::Put(body))]);
    trace.engine.store().take();
    let updated = trace.take().unwrap();
    assert!(
        matches!(&updated.changes, Changes::Edit(edits) if matches!(edits.as_slice(), [Edit::Update(_)]))
    );
    assert_eq!(trace.engine.store().take().seeks, 0);
    let base = trace.deliver(&demand, updated);
    let warm = trace.consumer.answer().unwrap();
    let cold = cold(&trace, &demand);
    assert_eq!(cold, trace.reference.window(&demand, [false; 2]).unwrap());
    assert_ne!(warm.rows, cold.rows);
    assert_eq!((&retained.low, &retained.high), (&warm.low, &warm.high));
    assert_eq!(trace.engine.return_credit(trace.lease, base).unwrap(), None);
}

#[test]
#[ignore = "large changed bodies, counted with hourly schedules"]
fn window_notice_overflow_gathers_only_uncached_changed_bodies() {
    let memory = Directories::default();
    let mut trace = Trace::new(memory.open(Path::new("notice-overflow"), 1).unwrap());
    trace.apply(std::iter::once(mark(all(), Coverage::Loaded)).chain((0..180).map(put)));
    let demand = demand(Anchor::Start);
    let first = trace.open(&demand);
    trace.present(&demand, first);
    for index in 20..35 {
        let mut edited = row(index);
        edited.fields[4] = Value::Text("b".repeat(300_000));
        trace.apply([delta(DeltaEdit::Put(edited))]);
    }
    trace.engine.store().take();
    let receipt = trace.take().unwrap();
    trace.present(&demand, receipt);
    let counts = trace.engine.store().take();
    assert_eq!(
        (counts.gathers, counts.primary_seeks, counts.order_reads),
        (1, 2, 0)
    );
    let retained = trace.consumer.answer().unwrap().rows.len();
    trace.apply([put(20)]);
    trace.engine.store().take();
    let receipt = trace.take().unwrap();
    assert_eq!(trace.engine.store().take().seeks, 0);
    let base = trace.deliver(&demand, receipt);
    let expected = trace
        .reference
        .window_with_targets(&demand, [false; 2], [None, Some(retained - 1)])
        .unwrap()
        .0;
    assert_eq!(trace.consumer.answer().unwrap(), &expected);
    assert!(cold(&trace, &demand).rows.len() > retained);
    assert_eq!(trace.engine.return_credit(trace.lease, base).unwrap(), None);
}

#[test]
fn window_move_preserves_a_prefix_change_at_the_same_suffix() {
    let memory = Directories::default();
    let mut trace = Trace::new(memory.open(Path::new("prefix-move"), 1).unwrap());
    trace.apply([mark(all(), Coverage::Loaded), put(0)]);
    let start = demand(Anchor::Start);
    let first = trace.open(&start);
    trace.present(&start, first);

    let mut destination = start.clone();
    destination.prefix = vec![Value::Text("other".into())];
    let mut edited = Message::from_row(row(0));
    edited.thread = "other".into();
    trace.apply([
        mark(
            Span {
                prefix: destination.prefix.clone(),
                ..all()
            },
            Coverage::Loaded,
        ),
        delta(DeltaEdit::Put(edited.row())),
    ]);
    let receipt = trace.move_to(&destination).unwrap();
    assert!(matches!(
        &receipt.changes,
        Changes::Edit(edits) if matches!(edits.as_slice(), [Edit::Move(_), Edit::Update(_)])
    ));
    trace.present(&destination, receipt);
}
