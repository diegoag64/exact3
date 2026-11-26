use crate::{Fault, *};
use exact_game_core::*;

#[derive(Clone, Copy, Default, Data)]
struct Args {
    paused: bool,
}
struct Idle;
impl Game for Idle {
    type Args = Args;
    fn registration() -> Registration {
        Registration::new().pause("paused")
    }
    fn setup(_: &mut World, _: &Args) {}
    fn tick(_: &mut World, _: &Input, _: &Args) {}
}
fn sim() -> Sim {
    Sim::new::<Idle>(Args::default(), 0, Identity::default()).unwrap()
}
fn driver(kind: u8) -> Rollback {
    match kind {
        0 => Rollback::new(sim()),
        1 => Rollback::with_window(sim(), 8),
        _ => Rollback::recording(sim(), 8, 1).unwrap(),
    }
}
fn presses(tick: u64, target: u64, names: std::ops::Range<u64>) -> Frame {
    Frame::Player {
        tick: Tick(tick),
        ordinal: 0,
        player: Player(0),
        events: names
            .map(|n| InputEvent {
                at: Tick(target),
                player: Player(0),
                kind: InputKind::Pressed(format!("action-{n}")),
            })
            .collect(),
    }
}
fn pause(tick: u64, at: u64, paused: bool) -> Frame {
    Frame::Arguments {
        tick: Tick(tick),
        ordinal: 1,
        events: vec![InputEvent {
            at: Tick(at),
            player: Player(0),
            kind: InputKind::Arguments(data::encode(&Args { paused })),
        }],
    }
}

fn atomic(kind: u8, target: u64, fault: Fault) {
    let mut d = driver(kind);
    d.fault = fault;
    d.advance([]).unwrap();
    d.advance([presses(1, target, 0..256)]).unwrap();
    let before = (d.sim().tick(), d.sim().hash(), d.sim().save(), d.retained());
    let boundaries = [0, 1, 2].map(|t| d.boundary_hash(Tick(t)));
    for _ in 0..2 {
        let err = d.receive(presses(0, target, 256..257)).unwrap_err();
        assert!(err.to_string().contains("256"), "{err}");
        assert!(
            (d.sim().tick(), d.sim().hash(), d.sim().save(), d.retained()) == before,
            "refusal changed the driver"
        );
        assert_eq!([0, 1, 2].map(|t| d.boundary_hash(Tick(t))), boundaries);
        assert!(d.frames_at(Tick(0)).is_empty(), "refusal changed the frame");
    }
    // Replaying the replaced slot must not queue the refused press again.
    d.receive(pause(0, 0, false)).unwrap();
    // This frame also reads the frontier, which must still be tick 2.
    let mut duplicate = presses(2, target.max(2), 0..1);
    d.advance([duplicate.clone()]).unwrap();
    assert_eq!(d.sim().tick(), Tick(3));
    assert_eq!(d.receive(duplicate.clone()).unwrap().resimulated_ticks, 0);
    if let Frame::Player { tick, events, .. } = &mut duplicate {
        *tick = Tick(3);
        events[0].at = Tick(target.max(3));
    }
    let before = d.sim().save();
    assert!(d.advance([presses(3, 10, 256..257)]).is_err());
    assert_eq!(d.sim().save(), before);
    d.advance([duplicate]).unwrap();
    if kind == 2 {
        d.confirm(Tick(3)).unwrap();
        let hash = d.sim().hash();
        let capsule = d.into_capsule().unwrap();
        let capsule = Capsule::decode(&capsule.encode()).unwrap();
        let mut replay = Replay::open::<Idle>(&capsule, Identity::default()).unwrap();
        replay.step_to(Tick(4)).unwrap();
        assert_eq!(replay.sim().hash(), hash);
    }
}
#[test]
fn catch_up_refusal_preserves_plain_and_recording_drivers() {
    for kind in 0..3 {
        for target in [1, 10] {
            atomic(kind, target, Fault::None);
        }
    }
}

#[cfg(debug_assertions)]
fn bounded(kind: u8, attempts: usize, fault: Fault) -> (usize, usize) {
    let mut d = driver(kind);
    d.fault = fault;
    d.advance([]).unwrap();
    d.advance([]).unwrap();
    d.receive(pause(0, 1, true)).unwrap();
    for _ in 0..attempts {
        let before = d.sim().save();
        if let Err(e) = d.advance([]) {
            assert_eq!(e.0.data.code, "E0994");
            assert_eq!(d.sim().save(), before);
        }
    }
    let kept = d.retained();
    assert!(
        kept.0 <= 9 && kept.1 <= 8,
        "stalled slots exceed window: {kept:?}"
    );
    let before = d.sim().save();
    assert!(
        d.receive(presses(8, 10, 0..1)).is_err(),
        "receive exceeded stalled window"
    );
    assert_eq!(d.sim().save(), before);
    d.receive(pause(1, 1, false)).unwrap();
    assert!(d.sim().tick() >= Tick(8));
    if kind == 2 {
        d.confirm(Tick(d.sim().tick().0 - 1)).unwrap();
        let capsule = d.into_capsule().unwrap();
        Replay::open::<Idle>(&capsule, Identity::default())
            .unwrap()
            .step_to(capsule.end_tick())
            .unwrap();
    }
    kept
}
#[cfg(debug_assertions)]
#[test]
fn stalled_slots_are_bounded_at_eight_and_sixty_four_attempts() {
    for kind in 0..3 {
        assert_eq!(
            bounded(kind, 8, Fault::None),
            bounded(kind, 64, Fault::None)
        );
    }
}

fn paused_capsule() -> Capsule {
    let s = Sim::new::<Idle>(Args { paused: true }, 0, Identity::default()).unwrap();
    let mut c = Recorder::start(&s, 8).unwrap().finish().unwrap();
    c.header.end_tick = Tick(1);
    Capsule::decode(&c.encode()).unwrap()
}
fn paused_playback(fault: Fault) {
    let c = paused_capsule();
    let mut r = Replay::open::<Idle>(&c, Identity::default()).unwrap();
    r.fault = fault;
    let e = r.seek(Tick(1)).unwrap_err();
    assert!(e.to_string().contains("tick 0"));
    assert!(e.to_string().contains("end 1"));
    #[cfg(debug_assertions)]
    assert_eq!(r.ticks_stepped(), 1, "playback retried a stalled tick");
    assert_eq!(r.step_to(Tick(1)).unwrap_err(), e);
    assert_eq!(
        replay_recording::<Idle>(&c, Identity::default()).unwrap_err(),
        e
    );
    let mut other = c.clone();
    let frames = vec![presses(0, 0, 0..1)];
    other.original = None;
    other.records.push(Record {
        tick: Tick(0),
        frames,
        hash: None,
        emitted: None,
        chain: 0,
    });
    let other = Capsule::decode(&other.encode()).unwrap();
    assert_eq!(
        first_divergence::<Idle>(&c, &other, Identity::default()).unwrap_err(),
        e
    );
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "refusal changed the driver")]
fn seeded_partial_catch_up_is_refused() {
    atomic(0, 10, Fault::KeepRefusedCatchUp);
}
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "stalled slots exceed window")]
fn seeded_unbounded_stall_is_refused() {
    bounded(0, 64, Fault::UnboundedStall);
}

#[test]
fn paused_playback_refuses_an_unreachable_end() {
    paused_playback(Fault::None);
}
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "playback retried a stalled tick")]
fn seeded_playback_retry_is_refused() {
    paused_playback(Fault::RetryStalledPlayback);
}

#[test]
fn checkpoint_before_recording_is_refused_without_changing_the_world() {
    let mut s = sim();
    let old = s.checkpoint();
    s.input(presses(0, 10, 0..1).events()[0].clone()).unwrap();
    let mut recorder = Recorder::start(&s, 1).unwrap();
    let before = (
        s.tick(),
        s.hash(),
        s.save(),
        s.world().revision(),
        s.input_cursor(),
    );
    let refused = s.restore(&old);
    assert_eq!(
        refused,
        Err(Refused::RestoreOtherRecording),
        "checkpoint before recording was restored"
    );
    let row = crate::cause::refused(refused.unwrap_err());
    assert_eq!(row.data.code, "E0175");
    assert!(row
        .to_string()
        .contains("finish or drop the recording first"));
    assert_eq!(
        (
            s.tick(),
            s.hash(),
            s.save(),
            s.world().revision(),
            s.input_cursor()
        ),
        before
    );
    s.step(1);
    recorder.observe(&s).unwrap();
    let capsule = Capsule::decode(&recorder.finish().unwrap().encode()).unwrap();
    let mut replay = Replay::open::<Idle>(&capsule, Identity::default()).unwrap();
    replay.step_to(Tick(1)).unwrap();
    assert_eq!(replay.sim().save(), s.save());
}

#[test]
fn recording_checkpoints_restore_and_open_and_inactive_recordings_do_not_restrict_restore() {
    let mut s = sim();
    let before = s.checkpoint();
    let recorder = Recorder::start(&s, 1).unwrap();
    let during = s.checkpoint();
    s.input(presses(0, 10, 0..1).events()[0].clone()).unwrap();
    s.restore(&during).unwrap();
    assert_eq!(s.save(), during.open().save());
    assert_eq!(before.open().save(), during.open().save());
    drop(recorder);
    s.restore(&before).unwrap();
    s.restore(&during).unwrap();
    let next = Recorder::start(&s, 1).unwrap();
    assert_eq!(
        s.restore(&during),
        Err(Refused::RestoreOtherRecording),
        "another recording reused its generation"
    );
    next.finish().unwrap();
    s.restore(&during).unwrap();
}

fn frontier_window(kind: u8, fault: Fault) {
    let mut d = driver(kind);
    d.fault = fault;
    for _ in 0..8 {
        d.advance([]).unwrap();
    }
    let before = (d.sim().save(), d.retained(), d.sim().world().revision());
    let frame = presses(8, 10, 0..1);
    assert!(
        d.receive(frame.clone()).is_err(),
        "receive exceeded frontier window"
    );
    assert_eq!(
        (d.sim().save(), d.retained(), d.sim().world().revision()),
        before,
        "full-window admission changed the world"
    );
    // Confirmation frees a slot for every kind; plain advance can also prune one.
    if kind == 2 {
        d.confirm(Tick(0)).unwrap();
        d.receive(frame.clone()).unwrap();
    }
    d.advance([frame]).unwrap();
    assert_eq!(d.retained(), (9, 8));
}
#[test]
fn a_frontier_receive_obeys_the_window_without_a_stall() {
    for kind in 0..3 {
        frontier_window(kind, Fault::None);
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_frame_restoration_is_refused_for_each_driver() {
    for kind in 0..3 {
        assert!(std::panic::catch_unwind(|| atomic(kind, 10, Fault::KeepRefusedFrame)).is_err());
    }
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "receive exceeded frontier window")]
fn seeded_frontier_admission_is_refused() {
    frontier_window(0, Fault::UnboundedStall);
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "full-window admission changed the world")]
fn seeded_admission_after_capture_is_refused() {
    frontier_window(0, Fault::LateAdmission);
}

fn recorded_resume(drop_resume: bool) {
    let record = |different: bool| {
        let mut s = sim();
        let mut r = Recorder::start(&s, 1).unwrap();
        s.step(1);
        r.observe(&s).unwrap();
        for event in pause(1, 1, true).events() {
            s.input(event.clone()).unwrap();
        }
        s.step(1);
        assert_eq!(s.tick(), Tick(1));
        r.observe(&s).unwrap();
        for event in pause(1, 1, false).events() {
            s.input(event.clone()).unwrap();
        }
        if different {
            s.input(presses(1, 3, 0..1).events()[0].clone()).unwrap();
        }
        s.step(1);
        r.observe(&s).unwrap();
        let mut capsule = r.finish().unwrap();
        if drop_resume {
            let Frame::Arguments { events, .. } =
                &mut capsule.records.last_mut().unwrap().frames[0]
            else {
                panic!("pause and resume arguments");
            };
            events.remove(1);
            capsule.rechain();
        }
        let c = Capsule::decode(&capsule.encode()).unwrap();
        (c, s.hash())
    };
    let (c, hash) = record(false);
    let mut replay = Replay::open::<Idle>(&c, Identity::default()).unwrap();
    replay
        .step_to(c.end_tick())
        .expect("recorded resume did not reach the end");
    assert_eq!(replay.sim().hash(), hash);
    replay.seek(Tick(0)).unwrap();
    replay.seek(c.end_tick()).unwrap();
    assert_eq!(replay.sim().hash(), hash);
    let difference = first_divergence::<Idle>(&c, &record(true).0, Identity::default())
        .unwrap()
        .unwrap();
    assert_eq!(difference.tick, Tick(1));
    assert!(difference.ticks_stepped >= 4);
}

#[test]
fn a_recorded_resume_on_the_stalled_tick_plays_through_step_seek_and_search() {
    recorded_resume(false);
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "recorded resume did not reach the end")]
fn seeded_missing_resume_is_refused() {
    recorded_resume(true);
}

/// The catch-up's other refusal: the ceiling on distinct active and pending content.
mod content_ceiling {
    use super::*;
    #[derive(Clone, Data)]
    struct Blob(#[data(owned)] Vec<u8>);
    components! { resources: [Blob] }
    struct Supplied;
    impl Game for Supplied {
        type Args = ();
        fn registration() -> Registration {
            Registration::new()
                .list(list())
                .supplied::<Blob>(|b, _| Ok(b))
        }
        fn setup(_: &mut World, _: &()) {}
        fn tick(_: &mut World, _: &Input, _: &()) {}
    }
    fn edit(tick: u64, digest: u64) -> Frame {
        Frame::Player {
            tick: Tick(tick),
            ordinal: 0,
            player: Player(0),
            events: vec![InputEvent {
                at: Tick(tick),
                player: Player(0),
                kind: InputKind::Content {
                    resource: Blob::ID,
                    digest,
                },
            }],
        }
    }
    // The late edit is within the ceiling beside the start's content, and over
    // it beside the edit the catch-up queues again after it. One driver: the
    // three kinds share this path, and `atomic` holds each of them to it.
    fn refused(fault: Fault) {
        let source = Content::default();
        let [a, b, c] = [(17, 1), (29, 129 << 20), (31, 128 << 20)]
            .map(|(byte, len)| source.add(data::encode(&Blob(vec![byte; len]))));
        let sim = Sim::new_with::<Supplied>((), 0, Identity::default(), &source, &[(Blob::ID, a)])
            .unwrap();
        let mut d = Rollback::new(sim);
        d.fault = fault;
        d.advance([]).unwrap();
        d.advance([edit(1, c)]).unwrap();
        let state = |d: &Rollback| {
            let sim = d.sim();
            let held = sim.world().resource::<Blob>().0[0];
            (sim.tick(), sim.hash(), sim.save(), d.retained(), held)
        };
        let before = state(&d);
        assert_eq!(before.4, 31);
        let boundaries = [0, 1, 2].map(|t| d.boundary_hash(Tick(t)));
        for _ in 0..2 {
            let err = d.receive(edit(0, b)).unwrap_err();
            assert!(err.to_string().contains("256 MiB"), "{err}");
            assert!(state(&d) == before, "refusal changed the driver");
            assert_eq!([0, 1, 2].map(|t| d.boundary_hash(Tick(t))), boundaries);
            assert!(d.frames_at(Tick(0)).is_empty(), "refusal changed the frame");
        }
        d.advance([]).unwrap();
        assert_eq!(d.sim().tick(), Tick(3));
    }
    #[test]
    fn a_catch_up_refused_by_the_content_ceiling_leaves_the_driver_as_it_was() {
        refused(Fault::None);
    }
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "refusal changed the driver")]
    fn seeded_partial_catch_up_at_the_content_ceiling_is_refused() {
        refused(Fault::KeepRefusedCatchUp);
    }
}
