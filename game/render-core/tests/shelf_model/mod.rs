//! Arrival timing is erased by moving every write before the word's first event.
mod reference;
use super::*;
use reference::{Event, Words};
struct Real {
    rig: Rig,
    checkpoint: Checkpoint,
    active_view: bool,
    other: Option<View>,
    checked: bool,
    checks: u64,
    generation: u32,
    written: u8,
    early: bool,
}
impl Real {
    fn new(pictures: u8, producers: u8, early: bool) -> Self {
        Self::scoped(pictures, producers, early, false)
    }
    fn scoped(pictures: u8, producers: u8, early: bool, view_only: bool) -> Self {
        let mut rig = Rig::scoped(pictures, producers, early, view_only);
        let checkpoint = rig.sim.checkpoint();
        Self {
            rig,
            checkpoint,
            active_view: true,
            other: None,
            checked: false,
            checks: 0,
            generation: 1,
            written: if early { (1 << pictures) - 1 } else { 0 },
            early,
        }
    }
    fn sync(&mut self) {
        let views: Vec<_> = self
            .active_view
            .then_some(&self.rig.view)
            .into_iter()
            .chain(self.other.as_ref())
            .collect();
        self.rig.renderer.sync(&self.rig.sim, &views);
    }
    fn check(&mut self) {
        if self.checked {
            invariant(self).unwrap();
            self.checks += 1;
        }
    }
    fn apply(&mut self, event: Event) {
        self.rig.visits.borrow_mut().clear();
        match event {
            Event::Write(i) => {
                if !self.early {
                    self.rig.write(i as usize);
                    self.written |= 1 << i;
                }
            }
            Event::Sync | Event::PresentSync => {
                if event == Event::PresentSync {
                    self.rig.sim.present(&Settings::default());
                }
                self.sync();
            }
            Event::Rebuild => {
                self.generation += 1;
                self.rig.renderer.rebuild(self.generation);
            }
            Event::Remove => {
                self.rig.renderer.forget(self.rig.view.id());
                self.active_view = false;
            }
            Event::Open | Event::OpenOther => {
                let mut view = View::new(
                    ViewId(if event == Event::Open { 2 } else { 1 }),
                    Size {
                        width: 64.0,
                        height: 64.0,
                    },
                    1.0,
                );
                self.rig.sim.view(&mut view, &Settings::default());
                if event == Event::Open {
                    self.rig.view = view;
                    self.active_view = true;
                } else {
                    self.other = Some(view);
                }
                self.sync();
            }
            Event::Restore => {
                self.rig.sim.restore(&self.checkpoint).unwrap();
                self.present();
            }
            _ => {
                self.rig.sim.edit(|w| {
                    let mut removed = None;
                    let mut moved = None;
                    w.query::<(&mut Actor, &mut Transform)>().for_each_entity(
                        |entity, (mut a, mut p)| match event {
                            Event::Move if a.0 == 1 => {
                                p.0.translation.x += 1.0;
                                moved = Some(entity);
                            }
                            Event::MoveEmitter if matches!(a.0, 0 | 3) => p.0.translation.x += 2.0,
                            Event::OrderEmitter if matches!(a.0, 0 | 3) => {
                                p.0.translation.y = -p.0.translation.y
                            }
                            Event::Tint if matches!(a.0, 0 | 3) => a.1 ^= 2,
                            Event::Extent if matches!(a.0, 0 | 3) => a.1 ^= 1,
                            Event::Free if matches!(a.0, 0 | 3) => a.0 = 4,
                            Event::Replace if matches!(a.0, 0 | 3 | 4) => {
                                a.0 = if a.0 == 3 { 0 } else { 3 }
                            }
                            Event::FreeTile if a.0 == 2 => removed = Some(entity),
                            _ => {}
                        },
                    );
                    if let Some(owner) = moved {
                        w.teleport(owner);
                    }
                    if let Some(owner) = removed {
                        w.despawn(owner);
                    }
                    if event == Event::Spawn {
                        w.spawn((Actor(1, 0), Transform(pose(100.0, 0.0))));
                    }
                });
                self.present();
            }
        }
        self.check();
    }
    fn present(&mut self) {
        self.rig.sim.present(&Settings::default());
        if self.active_view {
            self.rig.sim.view(&mut self.rig.view, &Settings::default());
        }
        if let Some(view) = &mut self.other {
            self.rig.sim.view(view, &Settings::default());
        }
    }
    fn finish(&mut self) {
        for i in 0..self.rig.records.len() {
            if self.written & (1 << i) == 0 {
                self.apply(Event::Write(i as u8));
            }
        }
        self.apply(Event::Sync);
    }
    fn snapshot(&mut self) -> Snapshot {
        let report = self
            .active_view
            .then_some(&self.rig.view)
            .into_iter()
            .chain(self.other.as_ref())
            .map(|view| {
                let mut report = self.rig.renderer.report(&self.rig.sim, view, 1.0);
                // Upload work belongs to event timing, not the displayed frame.
                report.totals.bytes_uploaded = 0;
                report
            })
            .collect();
        let mut buffers = Vec::new();
        for producer in 0..3 {
            if producer == 2 && self.rig.records.is_empty() {
                continue;
            }
            // Only the producers actually installed have a buffer.
            if producer >= usize::from(self.rig.sim.world().resource::<Config>().1) {
                break;
            }
            for scope in [None, Some(ViewId(0)), Some(ViewId(1)), Some(ViewId(2))] {
                let (records, bytes) = self.rig.renderer.pending_buffers(producer, scope);
                let bytes = if records.is_empty() {
                    Vec::new()
                } else {
                    bytes
                };
                buffers.push((records, bytes));
            }
        }
        Snapshot { report, buffers }
    }
}
#[derive(Debug, PartialEq)]
struct Snapshot {
    report: Vec<LookReport>,
    buffers: Vec<(Vec<RetainedDraw>, Vec<u8>)>,
}
fn law(late: &mut Real, early: &mut Real) -> Result<(), &'static str> {
    late.finish();
    early.finish();
    if late.snapshot() != early.snapshot() {
        Err("arrival timing changes the frame or look report")
    } else {
        Ok(())
    }
}
fn compare(path: &[Event], pictures: u8, producers: u8) -> u64 {
    compare_scoped(path, pictures, producers, false)
}
fn compare_scoped(path: &[Event], pictures: u8, producers: u8, view_only: bool) -> u64 {
    let mut late = Real::scoped(pictures, producers, false, view_only);
    let mut early = Real::scoped(pictures, producers, true, view_only);
    for run in [&mut late, &mut early] {
        run.checked = true;
        run.check();
    }
    let mut waiting = true;
    for &event in path {
        late.apply(event);
        early.apply(event);
        assert!(
            early.rig.visits.borrow().iter().all(|v| !v.1),
            "early arrival waits for nothing: {path:?}"
        );
        assert!(
            late.rig
                .visits
                .borrow()
                .iter()
                .all(|&(id, arrival)| !arrival || (waiting && id == 0)),
            "arrival visits only a waiting particle producer: {path:?}"
        );
        if matches!(event, Event::Sync | Event::PresentSync) && late.written == (1 << pictures) - 1
        {
            waiting = false;
            if late.active_view {
                ready_law(&mut late.rig).unwrap();
            }
        }
    }
    law(&mut late, &mut early).unwrap_or_else(|reason| {
        panic!("{reason}: pictures={pictures}, producers={producers}, {path:?}")
    });
    late.checks + early.checks
}
fn words(state: Words, path: &mut Vec<Event>, depth: usize, totals: &mut [u64; 3]) {
    if path.len() == depth {
        totals[2] += compare(path, state.pictures, state.producers);
        totals[0] += 1;
        totals[1] += path.len() as u64;
        return;
    }
    for event in state.events() {
        let mut next = state;
        next.apply(event);
        path.push(event);
        words(next, path, depth, totals);
        path.pop();
    }
}
/// Every word of `depth` events, for one to three pictures and two or three producers.
fn every_word(depth: usize) -> [u64; 3] {
    let mut totals = [0, 0, 0];
    for pictures in 1..=3 {
        for producers in 2..=3 {
            words(
                Words::new(pictures, producers),
                &mut Vec::new(),
                depth,
                &mut totals,
            );
            eprintln!(
                "pictures={pictures}, producers={producers}: {} words compared",
                totals[0]
            );
        }
    }
    eprintln!(
        "arrival law: {} words, {} paired events, {} complete frame/report comparisons; {} state invariant checks",
        totals[0], totals[1], totals[0], totals[2]
    );
    totals
}
/// The blocking unit's share of the law: a tenth of a second, where six events take minutes.
#[test]
fn every_shelf_word_through_two_events_has_the_same_arrived_frame() {
    assert!(every_word(2)[0] > 0);
}
#[test]
#[ignore = "the exhaustive arrival law runs hourly"]
fn every_shelf_word_through_six_events_has_the_same_arrived_frame() {
    assert!(every_word(6)[0] > 0);
}
#[test]
fn moved_and_edited_emitters_match_arrivals_before_the_first_event() {
    for event in [
        Event::MoveEmitter,
        Event::OrderEmitter,
        Event::Tint,
        Event::Extent,
        Event::Free,
        Event::Remove,
    ] {
        compare(
            &[
                event,
                Event::Sync,
                Event::Write(0),
                Event::Sync,
                Event::Write(1),
                Event::Sync,
            ],
            2,
            3,
        );
    }
}

#[cfg(debug_assertions)]
fn seeded_wait_time(seed: u8) {
    let mut late = Real::new(2, 3, false);
    let mut early = Real::new(2, 3, true);
    let saved: Vec<_> = [None, Some(ViewId(0))]
        .map(|scope| {
            late.rig
                .renderer
                .pending_buffers(0, scope)
                .0
                .into_iter()
                .filter(|(_, r, _)| r.words[1] & 15 == 14)
                .collect::<Vec<_>>()
        })
        .into();
    for event in [
        Event::MoveEmitter,
        Event::Sync,
        Event::OrderEmitter,
        Event::Sync,
    ] {
        late.apply(event);
        early.apply(event);
    }
    if seed == 2 {
        late.rig.asleep.set(true);
    }
    late.finish();
    if seed < 2 {
        for (scope, saved) in [None, Some(ViewId(0))].into_iter().zip(&saved) {
            late.rig
                .renderer
                .seed_wait_snapshot(0, scope, saved, seed == 0);
        }
    }
    assert_eq!(
        law(&mut late, &mut early),
        Err("arrival timing changes the frame or look report")
    );
    eprintln!(
        "arrival-order law alone refuses {}",
        [
            "pose captured at wait registration",
            "order captured at wait registration",
            "removed wake"
        ][seed as usize]
    );
}
#[cfg(debug_assertions)]
#[test]
fn seeded_wait_time_pose_is_refused_by_arrival_order_alone() {
    seeded_wait_time(0);
}
#[cfg(debug_assertions)]
#[test]
fn seeded_wait_time_order_is_refused_by_arrival_order_alone() {
    seeded_wait_time(1);
}
#[cfg(debug_assertions)]
#[test]
fn seeded_removed_wake_is_refused_by_arrival_order_alone() {
    seeded_wait_time(2);
}

fn ready_law(r: &mut Rig) -> Result<(), &'static str> {
    for scope in [None, Some(ViewId(0)), Some(ViewId(1)), Some(ViewId(2))] {
        let (records, payloads) = r.renderer.pending_buffers(0, scope);
        let word = |at| u32::from_le_bytes(payloads[at..at + 4].try_into().unwrap());
        for (_, record, _) in records
            .iter()
            .filter(|(_, record, _)| record.words[1] & 15 == 14)
        {
            let base = record.words[0] as usize;
            let frame = (base + word(base * 48 + 140) as usize) * 48;
            if matches!(word(frame + 44) & 15, 13 | 15) {
                return Err("ready shelf retains a placeholder");
            }
        }
    }
    Ok(())
}
fn visits_law(r: &Rig) -> Result<(), &'static str> {
    if r.visits
        .borrow()
        .iter()
        .any(|&(id, arrival)| id != 0 || !arrival)
    {
        Err("arrival visits a producer that did not wait")
    } else {
        Ok(())
    }
}
#[test]
fn readiness_leaves_no_placeholder_and_visits_no_sprite_or_tile_wait() {
    let mut r = Rig::new();
    r.write(0);
    r.sync();
    r.write(1);
    r.sync();
    ready_law(&mut r).unwrap();
    visits_law(&r).unwrap();
    r.sync();
    assert!(
        r.visits.borrow().is_empty(),
        "empty wait set visits nothing"
    );
}
#[test]
fn retired_particle_view_is_not_visited_at_readiness() {
    let mut r = Rig::new();
    r.renderer.forget(ViewId(0));
    r.visits.borrow_mut().clear();
    r.write(0);
    r.write(1);
    r.renderer.sync(&r.sim, &[]);
    assert_eq!(
        &*r.visits.borrow(),
        &[(0, true)],
        "only the world's particle wait remains"
    );
}
#[cfg(debug_assertions)]
#[test]
fn seeded_own_picture_notification_is_refused_by_placeholder_law() {
    let mut r = Rig::new();
    r.renderer.inject(RenderFault::ArrivalOwnProducerOnly);
    r.write(0);
    r.sync();
    r.write(1);
    r.sync();
    assert_eq!(ready_law(&mut r), Err("ready shelf retains a placeholder"));
}
#[cfg(debug_assertions)]
#[test]
fn seeded_world_reread_is_refused_by_waiting_producer_law() {
    let mut real = Real::new(2, 3, false);
    real.rig.renderer.inject(RenderFault::ArrivalReadsWorld);
    real.apply(Event::Move);
    real.apply(Event::Sync);
    real.rig.write(0);
    real.rig.write(1);
    real.rig.sync();
    assert_eq!(
        visits_law(&real.rig),
        Err("arrival visits a producer that did not wait")
    );
}
#[cfg(debug_assertions)]
#[test]
fn seeded_retained_wait_is_refused_by_empty_list_law() {
    let mut r = Rig::new();
    r.renderer.inject(RenderFault::ArrivalWaitRetained);
    r.write(0);
    r.write(1);
    r.sync();
    r.sync();
    assert!(
        !r.visits.borrow().is_empty(),
        "seed must violate empty wait set visits nothing"
    );
}

#[cfg(debug_assertions)]
mod idle {
    use super::*;
    struct Quiet;
    impl Producer for Quiet {
        fn register(&mut self, r: &mut Registrar<'_>) {
            r.name("quiet");
            r.pipeline(Pipeline::new(Role::DepthOnly, "unused", &[]));
        }
        fn sync(&mut self, _: &Changes<'_>, _: &mut Records<'_>) {
            panic!("a quiet producer was visited");
        }
        fn draw(&self, _: Role, _: &mut Pass<'_>) {}
        fn report(&self, _: &ViewMath, _: &mut Reported<'_>) {}
    }
    fn idle_cost(seed: bool) -> Result<(), &'static str> {
        for count in [2, 16] {
            let mut real = Real::new(1, 2, false);
            let mut renderer = Renderer::new(exact_gpu_device::Capabilities::default(), 1, 3);
            for _ in 0..count {
                renderer.add(Quiet);
            }
            real.rig.sim.edit(|w| {
                let mut owners = Vec::new();
                w.query::<&Actor>().for_each_entity(|e, _| owners.push(e));
                for owner in owners {
                    w.despawn(owner);
                }
            });
            real.rig.sim.present(&Settings::default());
            renderer.sync(&real.rig.sim, &[]);
            if seed {
                renderer.inject(RenderFault::ArrivalIdleScan);
            }
            let before = renderer.counters().arrival_work;
            renderer.sync(&real.rig.sim, &[]);
            let after = renderer.counters().arrival_work;
            let work: [u64; 3] = std::array::from_fn(|i| after[i] - before[i]);
            if work != [1, 0, 0] {
                return Err("empty arrivals cost one list check and no producer probe or visit");
            }
            eprintln!("{count} producers, no waits: list checks 1, producer probes 0, visits 0");
        }
        Ok(())
    }
    #[test]
    fn an_empty_arrival_list_costs_one_check_at_two_and_sixteen_producers() {
        idle_cost(false).unwrap();
    }
    #[test]
    fn seeded_idle_producer_scan_is_refused() {
        assert_eq!(
            idle_cost(true),
            Err("empty arrivals cost one list check and no producer probe or visit")
        );
    }
}

#[test]
fn a_new_view_resolves_a_shelf_completed_after_retirement() {
    let mut late = Real::new(2, 3, false);
    late.rig = Rig::scoped(2, 3, false, true);
    let mut early = Real::new(2, 3, true);
    early.rig = Rig::scoped(2, 3, true, true);
    for run in [&mut late, &mut early] {
        run.apply(Event::Remove);
        run.apply(Event::Write(0));
        run.apply(Event::Write(1));
        run.rig.view = View::new(
            ViewId(1),
            Size {
                width: 64.0,
                height: 64.0,
            },
            1.0,
        );
        run.active_view = true;
        run.rig.sim.view(&mut run.rig.view, &Settings::default());
        run.sync();
    }
    assert_eq!(
        late.rig.renderer.pending_buffers(0, Some(ViewId(1))),
        early.rig.renderer.pending_buffers(0, Some(ViewId(1)))
    );
    assert_eq!(late.snapshot().report, early.snapshot().report);
}

// The two definitions each carry one frame after their four-row effect records.
fn invariant(run: &Real) -> Result<(), &'static str> {
    let (_, payloads) = run.rig.renderer.pending_buffers(0, None);
    let pending = [0, 4 * 48].into_iter().any(|effect| {
        let offset = u32::from_le_bytes(payloads[effect + 140..effect + 144].try_into().unwrap());
        matches!(payloads[effect + offset as usize * 48 + 44] & 15, 13 | 15)
    });
    if !pending {
        return Ok(());
    }
    let synced = run
        .rig
        .visits
        .borrow()
        .iter()
        .any(|&(producer, _)| producer == 0);
    if synced && run.rig.shelf.ready() {
        return Err("synced producer retains pending frames beside a ready shelf");
    }
    let waits = run.rig.renderer.pending_scopes(0);
    for scope in [None, Some(ViewId(0)), Some(ViewId(1)), Some(ViewId(2))] {
        if !run.rig.renderer.pending_buffers(0, scope).0.is_empty() && !waits.contains(&scope) {
            return Err("pending frames have a live drawing scope without a wait");
        }
    }
    Ok(())
}
#[cfg(debug_assertions)]
#[test]
fn seeded_dispatch_only_resolution_is_refused_by_state_invariant() {
    invariant_seed(
        1,
        "synced producer retains pending frames beside a ready shelf",
    );
}
#[cfg(debug_assertions)]
#[test]
fn seeded_missing_wait_after_retirement_is_refused_by_state_invariant() {
    invariant_seed(2, "pending frames have a live drawing scope without a wait");
}
#[cfg(debug_assertions)]
fn invariant_seed(seed: u8, reason: &'static str) {
    let mut run = Real::new(2, 3, false);
    run.rig = Rig::scoped(2, 3, false, true);
    run.apply(Event::Remove);
    if seed == 1 {
        run.apply(Event::Write(0));
        run.apply(Event::Write(1));
    }
    run.rig.arrival_seed.set(seed);
    run.rig.view = View::new(
        ViewId(1),
        Size {
            width: 64.0,
            height: 64.0,
        },
        1.0,
    );
    run.active_view = true;
    run.rig.sim.view(&mut run.rig.view, &Settings::default());
    run.sync();
    assert_eq!(invariant(&run), Err(reason));
    eprintln!("state invariant alone refuses seed {seed}: {reason}");
}

#[test]
fn view_only_and_shared_views_keep_the_arrival_order_law() {
    let mut words = 0;
    let mut events = 0;
    let mut checks = 0;
    for view_only in [false, true] {
        for pictures in 1..=3 {
            for producers in 2..=3 {
                for edit in [
                    Event::Sync,
                    Event::MoveEmitter,
                    Event::OrderEmitter,
                    Event::Tint,
                    Event::Extent,
                    Event::Free,
                ] {
                    for other in [false, true] {
                        for arrival in 0..3 {
                            let mut path = vec![edit, Event::Sync];
                            if other {
                                path.push(Event::OpenOther);
                            }
                            for phase in 0..3 {
                                if phase == arrival {
                                    path.extend((0..pictures).rev().map(Event::Write));
                                    path.push(Event::Sync);
                                }
                                if phase == 0 {
                                    path.push(Event::Remove);
                                }
                                if phase == 1 {
                                    path.push(Event::Open);
                                }
                            }
                            checks += compare_scoped(&path, pictures, producers, view_only);
                            words += 1;
                            events += path.len();
                        }
                    }
                }
            }
        }
    }
    eprintln!("view lifecycle law: {words} words, {events} paired events, {words} complete frame/report comparisons; {checks} state invariant checks");
    eprintln!("words: view-only or world+view; optional second view; move/order/tint/extent/free; arrivals before retirement, between views, or after reopening; retire first view and open another on the same renderer");
}

#[test]
fn mixed_sprite_and_particle_waits_dispatch_once_per_scope() {
    let mut late = Real::new(2, 2, false);
    let mut early = Real::new(2, 2, true);
    for run in [&mut late, &mut early] {
        run.rig.sim.edit(|w| {
            w.query::<&mut Actor>().for_each(|mut actor| {
                if actor.0 == 0 {
                    actor.1 |= 4;
                }
            });
        });
        run.present();
        run.sync();
    }
    for event in [Event::Write(0), Event::Sync, Event::Write(1), Event::Sync] {
        late.apply(event);
        early.apply(event);
    }
    assert_eq!(&*late.rig.visits.borrow(), &[(0, true), (0, true)]);
    assert!(early.rig.visits.borrow().is_empty());
    assert!(late.rig.renderer.pending_scopes(0).is_empty());
    assert_eq!(late.snapshot(), early.snapshot());
    let frame = |run: &mut Real| {
        exact_gpu_device::encode(&run.rig.renderer.frame(
            &run.rig.sim,
            &run.rig.view,
            1.0,
            exact_gpu_device::PresentTarget::Surface {
                surface: exact_gpu_device::SurfaceId(0),
                texture: exact_gpu_device::Handle::new(0, 1),
            },
        ))
    };
    assert_eq!(frame(&mut late), frame(&mut early));
    for run in [&mut late, &mut early] {
        run.apply(Event::Sync);
        assert!(run.rig.visits.borrow().is_empty());
    }
    eprintln!("mixed sprite/particle arrival: 1 word, 6 events; final dispatches 1 world + 1 view, ready 0; idle 0");
}
