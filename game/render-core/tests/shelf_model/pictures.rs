//! The same retained world with pictures before its first sync or after it.
use super::*;
use exact_game_2d::{Atlas, Blend, Order};

struct Pictures;
impl Game for Pictures {
    type Args = ();
    fn registration() -> Registration {
        Stage::registration()
    }
    fn setup(w: &mut World, _: &()) {
        for kind in 0..3 {
            w.spawn((
                Actor(kind, 0),
                Transform(pose(100.0 + f32::from(kind), 1.0)),
            ));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Actor>(w, |_, a, out| match a.0 {
            0 | 3 => {
                let sprite = if a.0 == 3 {
                    Sprite::cell(0, Vec2::splat(3.0))
                } else {
                    Sprite::of(Picture(10)).size(Vec2::splat(3.0))
                };
                out.look(
                    sprite
                        .flip([a.0 == 3, false])
                        .blend(Blend::Alpha)
                        .order(if a.1 == 0 { Order::Y } else { Order::Key(1) }),
                );
            }
            1 => {
                out.look(Lamp);
            }
            4 | 5 => {
                out.look(
                    Sprite::cell(0, Vec2::splat(if a.0 == 4 { 5.0 } else { 1.0 }))
                        .tint(if a.0 == 4 {
                            [220, 30, 40, 255]
                        } else {
                            [30, 60, 230, 255]
                        })
                        .blend(Blend::Alpha)
                        .order(Order::Key(if a.0 == 4 { 0 } else { 2 })),
                );
            }
            2 => {
                let mut cells = Layer::default();
                cells.set([0, 0], Cell { tile: 1, flags: 0 });
                let mut layer = TileLayer::new(&cells);
                layer.order = Order::Y;
                out.look(layer);
            }
            _ => {}
        });
    }
    fn view(w: &Read, v: &mut ViewTick) {
        w.query::<&Actor>().for_each_entity(|e, a| {
            if a.0 == 0 && a.1 == 0 {
                v.look(e, Sprite::of(Picture(10)).size(Vec2::ONE).order(Order::Y));
            }
        });
        v.camera(Camera::new(pose(100.0, 0.0), Lens::orthographic(16.0)));
    }
}
struct Run {
    sim: Sim,
    renderer: Renderer,
    view: View,
    arrival: Arrival,
    records: Vec<(u64, Vec<u8>)>,
    checkpoint: Checkpoint,
    visits: Visits,
    written: u8,
    active: bool,
    #[cfg(debug_assertions)]
    work: [Rc<Flag<u64>>; 2],
}
impl Run {
    fn new(early: bool) -> Self {
        Self::waiting::<true>(early, false)
    }
    fn waiting<const WAIT: bool>(early: bool, _scan: bool) -> Self {
        let shelf = Shelf::default();
        let mut records = Vec::new();
        let entries: Vec<_> = (0..3)
            .map(|i| {
                let bytes = record::write_picture(
                    [2, 2],
                    Sampling::Nearest,
                    0,
                    record::Cut::Grid { cols: 1, rows: 1 },
                    &[40 + i * 50, 180, 60, 255].repeat(4),
                );
                let mut hash = data::Hasher::new();
                hash.bytes(&bytes);
                let digest = hash.finish();
                let entry = Entry {
                    handle: 10 + u64::from(i),
                    digest,
                    group: START,
                    bytes: bytes.len() as u32,
                    kind: Kind::Picture,
                    place: if i == 0 { Place::Nearest } else { Place::Own },
                    sampling: Sampling::Nearest,
                    border: 0,
                    layer: if i == 0 { 0 } else { u32::MAX },
                    origin: [0, 0],
                    size: [2, 2],
                    cells: Cells::Grid([1, 1]),
                    keepers: u32::from(i != 0),
                };
                records.push((digest, bytes));
                entry
            })
            .collect();
        let arrival =
            Arrival::begin(&shelf, catalogue::write(2, [1, 0], &entries, &[]), 4096).unwrap();
        let mut renderer = Renderer::new(Default::default(), 1, 1);
        let visits = Visits::default();
        let sprites = Sprites::new(Atlas::flat(1, 1, &[[255; 4]])).pictures_with::<WAIT>(&shelf);
        let tiles = Tiles::of_with::<WAIT>(&shelf, Texture(12));
        #[cfg(debug_assertions)]
        let work = if WAIT {
            [sprites.picture_work(), tiles.picture_work()]
        } else {
            [Rc::default(), Rc::default()]
        };
        #[cfg(debug_assertions)]
        if _scan {
            sprites.seed_picture_scan();
            tiles.seed_picture_scan();
        }
        renderer.add(Traced(0, sprites, visits.clone(), Rc::default()));
        renderer.add(Traced(
            1,
            Unrelated(Sprites::kept(&shelf, Texture(11))),
            visits.clone(),
            Rc::default(),
        ));
        renderer.add(Traced(2, tiles, visits.clone(), Rc::default()));
        let mut sim = Sim::new::<Pictures>((), 1, Identity::default()).unwrap();
        let checkpoint = sim.checkpoint();
        let view = View::new(
            ViewId(0),
            Size {
                width: 64.0,
                height: 64.0,
            },
            1.0,
        );
        let mut run = Self {
            sim,
            renderer,
            view,
            arrival,
            records,
            checkpoint,
            visits,
            written: 0,
            active: true,
            #[cfg(debug_assertions)]
            work,
        };
        if early {
            run.write(0);
            run.write(1);
            run.write(2);
        }
        run.present();
        run.sync();
        run
    }
    fn write(&mut self, i: usize) {
        if self.written & (1 << i) != 0 {
            return;
        }
        let (digest, bytes) = &self.records[i];
        self.arrival.record(*digest, bytes.clone()).unwrap();
        self.arrival
            .step(&mut |target, rect, bytes| {
                exact_game_2d::write_rows(&mut self.renderer, target, rect, bytes)
            })
            .unwrap();
        self.written |= 1 << i;
    }
    fn present(&mut self) {
        self.sim.present(&Settings::default());
        if self.active {
            self.sim.view(&mut self.view, &Settings::default());
        }
    }
    fn sync(&mut self) {
        self.visits.borrow_mut().clear();
        self.renderer.sync(
            &self.sim,
            &if self.active {
                vec![&self.view]
            } else {
                vec![]
            },
        );
    }
    fn finish(&mut self) {
        for i in 0..3 {
            self.write(i);
        }
        self.sync();
    }
    fn report(&mut self) -> LookReport {
        let mut report = self.renderer.report(&self.sim, &self.view, 1.0);
        report.totals.bytes_uploaded = 0;
        report
    }
}
fn same(late: &mut Run, early: &mut Run) -> Result<(), &'static str> {
    late.finish();
    early.finish();
    if late.visits.borrow().iter().any(|&(_, arrival)| !arrival) {
        return Err("readiness rereads the world");
    }
    if (0..3).any(|p| !late.renderer.pending_scopes(p).is_empty()) {
        return Err("ready payloads retain a wait");
    }
    if late.active && late.report() != early.report() {
        return Err("arrival changes the look report");
    }
    for producer in 0..3 {
        for scope in [None, Some(ViewId(0))] {
            let (left, lb) = late.renderer.pending_buffers(producer, scope);
            let (right, rb) = early.renderer.pending_buffers(producer, scope);
            if left != right {
                return Err("arrival changes retained draws");
            }
            for (_, record, _) in left {
                let at = record.payload.unwrap().index() as usize * 48;
                if lb[at..at + 48] != rb[at..at + 48] {
                    return Err("arrival changes a live payload");
                }
            }
        }
    }
    if late.active {
        let frame = |run: &mut Run| {
            exact_gpu_device::encode(&run.renderer.frame(
                &run.sim,
                &run.view,
                1.0,
                host::target(0, 1),
            ))
        };
        if frame(late) != frame(early) {
            return Err("arrival changes the encoded frame");
        }
    }
    Ok(())
}
#[test]
fn sprite_and_kept_tile_resolve_when_another_picture_completes_the_shelf() {
    {
        let mut late = Run::new(false);
        let mut early = Run::new(true);
        late.write(0);
        late.write(2);
        late.sync();
        late.write(1);
        late.sync();
        assert_eq!(
            late.report(),
            early.report(),
            "the first sync after B must suffice"
        );
        same(&mut late, &mut early).unwrap();
    }
}

#[derive(Clone, Copy, Debug)]
enum Event {
    Write(u8),
    Sync,
    Present,
    Move,
    Spawn,
    Remove,
    Replace,
    Retire,
    Restore,
    Order,
    Tile,
}
const EVENTS: [Event; 13] = [
    Event::Write(0),
    Event::Write(1),
    Event::Write(2),
    Event::Sync,
    Event::Present,
    Event::Move,
    Event::Spawn,
    Event::Remove,
    Event::Replace,
    Event::Retire,
    Event::Restore,
    Event::Order,
    Event::Tile,
];
impl Run {
    fn apply(&mut self, event: Event) {
        match event {
            Event::Write(i) => {
                self.write(i as usize);
                return;
            }
            Event::Sync => {
                self.sync();
                return;
            }
            Event::Retire => {
                self.renderer.forget(self.view.id());
                self.active = false;
                return;
            }
            Event::Restore => self.sim.restore(&self.checkpoint).unwrap(),
            Event::Present => {}
            _ => self.sim.edit(|w| {
                let mut remove = None;
                let mut moved = Vec::new();
                w.query::<(&mut Actor, &mut Transform)>()
                    .for_each_entity(|e, (mut a, mut p)| match event {
                        Event::Move => {
                            p.0.translation.x += 2.0;
                            moved.push(e);
                        }
                        Event::Order => p.0.translation.y = -p.0.translation.y,
                        Event::Remove if a.0 == 0 => remove = Some(e),
                        Event::Tile if a.0 == 2 => remove = Some(e),
                        Event::Replace if matches!(a.0, 0 | 3) => {
                            a.0 = if a.0 == 0 { 3 } else { 0 }
                        }
                        _ => {}
                    });
                for entity in moved {
                    w.teleport(entity);
                }
                if let Some(e) = remove {
                    w.despawn(e);
                }
                if matches!(event, Event::Spawn) {
                    w.spawn((Actor(0, 0), Transform(pose(102.0, -1.0))));
                }
            }),
        }
        self.present();
        self.sync();
    }
}
fn walk(path: &mut Vec<Event>, depth: usize) -> u64 {
    if path.len() == depth {
        let mut late = Run::new(false);
        let mut early = Run::new(true);
        for &event in path.iter() {
            late.apply(event);
            early.apply(event);
        }
        same(&mut late, &mut early).unwrap_or_else(|why| panic!("{why}: {path:?}"));
        return 1;
    }
    EVENTS
        .into_iter()
        .map(|e| {
            path.push(e);
            let n = walk(path, depth);
            path.pop();
            n
        })
        .sum()
}
#[test]
fn sprite_and_tile_arrival_law_through_two_events() {
    {
        let count = walk(&mut Vec::new(), 2);
        assert_eq!(count, 169);
        eprintln!("sprite/tile arrival: {count} words, {} events", count * 2);
    }
}
#[test]
#[ignore = "the exhaustive sprite and tile arrival law runs hourly"]
fn sprite_and_tile_arrival_law_through_four_events() {
    {
        let count = walk(&mut Vec::new(), 4);
        assert_eq!(count, 28_561);
        eprintln!("sprite/tile arrival: {count} words, {} events", count * 4);
        all_orders_and_changes();
    }
}

#[cfg(debug_assertions)]
#[test]
fn arrival_law_refuses_own_write_retained_wait_and_world_reread() {
    for fault in [
        RenderFault::ArrivalOwnProducerOnly,
        RenderFault::ArrivalWaitRetained,
        RenderFault::ArrivalReadsWorld,
    ] {
        let mut late = Run::new(false);
        let mut early = Run::new(true);
        late.apply(Event::Move);
        early.apply(Event::Move);
        late.renderer.inject(fault);
        late.write(0);
        late.write(2);
        let result = same(&mut late, &mut early);
        assert!(result.is_err(), "seed {fault:?}");
        eprintln!("arrival law refuses {fault:?}: {result:?}");
    }
}
#[cfg(debug_assertions)]
#[test]
fn arrival_law_refuses_a_record_recreated_with_identity_pose_or_stale_order() {
    for producer in [0, 2] {
        for identity in [false, true] {
            let mut late = Run::new(false);
            let mut early = Run::new(true);
            let mut saved = late.renderer.pending_buffers(producer, None).0;
            if identity {
                for (_, _, pair) in &mut saved {
                    *pair = (Pose::IDENTITY, Pose::IDENTITY);
                }
            }
            for event in [Event::Move, Event::Order] {
                late.apply(event);
                early.apply(event);
            }
            late.finish();
            late.renderer
                .seed_wait_snapshot(producer, None, &saved, identity);
            let result = same(&mut late, &mut early);
            assert!(
                result.is_err(),
                "record-at-readiness seed, producer {producer}, identity={identity}"
            );
            eprintln!("arrival law refuses record-at-readiness: producer {producer}, identity={identity}: {result:?}");
        }
    }
}

use crate::common as host;
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn late_sprite_pixels_keep_the_middle_order_and_nonidentity_pose() {
    let mut run = Run::new(false);
    run.sim.edit(|w| {
        w.query::<&mut Actor>().for_each(|mut a| {
            if a.0 == 0 {
                a.1 = 1;
            } else {
                a.0 = 6;
            }
        });
        w.spawn((Actor(4, 0), Transform(pose(100.0, 1.0))));
        w.spawn((Actor(5, 0), Transform(pose(101.5, 1.0))));
    });
    run.present();
    run.sync();
    let mut device =
        host::device::open("late sprite placement").expect("the pixel law needs an adapter");
    host::device::attach(&mut device, 0, [64, 64]).unwrap();
    let frame = run
        .renderer
        .frame(&run.sim, &run.view, 1.0, host::target(0, 1));
    let before = host::device::draw(&mut device, frame, 0).unwrap();
    assert_eq!(
        before[28 * 64 + 32],
        if cfg!(debug_assertions) {
            [255, 0, 255, 255]
        } else {
            [220, 30, 40, 255]
        }
    );
    run.write(2);
    run.write(1);
    run.sync();
    run.write(0);
    run.sync();
    let frame = run
        .renderer
        .frame(&run.sim, &run.view, 1.0, host::target(0, 1));
    let pixels = host::device::draw(&mut device, frame, 0).unwrap();
    for (x, colour) in [
        (24, [220, 30, 40, 255]),
        (32, [40, 180, 60, 255]),
        (38, [30, 60, 230, 255]),
    ] {
        assert_eq!(pixels[28 * 64 + x], colour, "pixel {x},28");
    }
    assert_eq!(pixels[0], [0, 0, 0, 255]);
}

#[cfg(debug_assertions)]
fn pending_work(count: u64, scan: bool) -> Result<(), &'static str> {
    {
        let mut run = Run::waiting::<true>(false, scan);
        run.apply(Event::Retire);
        run.sim.edit(|w| {
            for kind in [0, 2] {
                for _ in 1..count {
                    w.spawn((Actor(kind, 0), Transform(pose(100.0, 1.0))));
                }
            }
            for _ in 0..count {
                w.spawn((Actor(4, 0), Transform(pose(100.0, 1.0))));
            }
        });
        run.present();
        run.sync();
        let before = run.work.each_ref().map(|w| w.get());
        run.finish();
        let visits = std::array::from_fn::<_, 2, _>(|i| run.work[i].get() - before[i]);
        eprintln!("{count} pending payloads, scan {scan}: resolver inspections {visits:?}");
        if visits != [count; 2] {
            return Err("readiness scans beyond pending payloads");
        }
        let before = run.work.each_ref().map(|w| w.get());
        let idle = run.renderer.counters().arrival_work;
        run.sync();
        assert_eq!(run.work.each_ref().map(|w| w.get()), before);
        let after = run.renderer.counters().arrival_work;
        assert_eq!(
            std::array::from_fn::<_, 3, _>(|i| after[i] - idle[i]),
            [1, 0, 0]
        );
        eprintln!(
            "{count} pending sprites and tiles: {count} visits each, then zero; idle one check"
        );
    }
    Ok(())
}
#[cfg(debug_assertions)]
#[test]
fn readiness_visits_only_eight_and_sixty_four_pending_payloads() {
    for count in [8, 64] {
        pending_work(count, false).unwrap();
    }
}
#[cfg(debug_assertions)]
#[test]
fn seeded_readiness_scan_is_refused_by_the_pending_work_bound() {
    let results = [8, 64].map(|count| pending_work(count, true));
    assert_eq!(results, [Err("readiness scans beyond pending payloads"); 2]);
}

#[path = "constructors.rs"]
mod constructors;

#[test]
fn pending_draws_keep_their_pose_order_and_payload_slot_before_arrival() {
    let mut late = Run::new(false);
    let early = Run::new(true);
    for producer in [0, 2] {
        for scope in [None, Some(ViewId(0))] {
            let records = late.renderer.pending_buffers(producer, scope).0;
            assert_eq!(records, early.renderer.pending_buffers(producer, scope).0);
            assert!(records.iter().all(|(_, _, pair)| pair.1 != Pose::IDENTITY));
        }
    }
    let pending = late
        .report()
        .seen
        .into_iter()
        .filter(|r| matches!(r.producer, "sprites" | "tiles"))
        .count();
    assert_eq!(pending, if cfg!(debug_assertions) { 3 } else { 0 });
}

fn all_orders_and_changes() {
    let mut counts = [0, 0];
    for first in 0..3 {
        for second in (0..3).filter(|i| *i != first) {
            let third = 3 - first - second;
            for edit in [
                Event::Move,
                Event::Spawn,
                Event::Remove,
                Event::Replace,
                Event::Retire,
                Event::Restore,
                Event::Order,
                Event::Tile,
            ] {
                for position in 0..4 {
                    for present in [false, true] {
                        let mut path = Vec::new();
                        for (at, picture) in [first, second, third].into_iter().enumerate() {
                            if position == at {
                                path.push(edit);
                            }
                            path.push(Event::Write(picture));
                            if present {
                                path.push(Event::Present);
                            }
                        }
                        if position == 3 {
                            path.push(edit);
                        }
                        let mut late = Run::new(false);
                        let mut early = Run::new(true);
                        for &event in &path {
                            late.apply(event);
                            early.apply(event);
                        }
                        same(&mut late, &mut early).unwrap_or_else(|why| panic!("{why}: {path:?}"));
                        counts[0] += 1;
                        counts[1] += path.len();
                    }
                }
            }
        }
    }
    assert_eq!(counts, [384, 2112]);
    eprintln!("all arrival permutations with each change at each boundary, present or none: {} cases, {} events", counts[0], counts[1]);
}
