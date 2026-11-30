use crate::*;
use exact_game_core::{
    self as core, components, CueKind, Data, Delivery, Game, Identity, Input, InputEvent,
    InputKind, Player, Pointer, PointerPhase, Policy, Ray, Registration, Section, Sim, Tick, World,
};
use exact_game_drift::{Args, Drift, Seeded, SEED};
use std::panic::{catch_unwind, AssertUnwindSafe};

pub(super) fn event(at: u64, player: u8, kind: InputKind) -> InputEvent {
    InputEvent {
        at: Tick(at),
        player: Player(player),
        kind,
    }
}
pub(super) fn player(tick: u64, who: u8, kinds: Vec<InputKind>) -> Frame {
    Frame::Player {
        ordinal: 256 + u64::from(who),
        tick: Tick(tick),
        player: Player(who),
        events: kinds
            .into_iter()
            .map(|kind| event(tick, who, kind))
            .collect(),
    }
}
fn args(bodies: u32) -> Args {
    Args {
        bodies,
        movers: if bodies < 100 { 2 } else { 100 },
        clustered: true,
        drifters: 4,
        extra_roll: 0,
        seeded: Seeded::None,
    }
}
fn sim(bodies: u32) -> Sim {
    Sim::new::<Drift>(args(bodies), SEED, Identity::default()).unwrap()
}
pub(super) fn scripted(n: u64, changed: Option<u64>, fault: Fault) -> (Capsule, Vec<u64>) {
    let mut sim = sim(64);
    let mut recorder = Recorder::start(&sim, 8).unwrap();
    recorder.checkpoints_every(64);
    recorder.fault = fault;
    let mut hashes = vec![sim.hash()];
    for t in 0..n {
        if t == 10 {
            sim.input(event(30, 0, InputKind::Pressed("gust".into())))
                .unwrap();
        }
        if t == 100 || t == 300 {
            let mut a = args(64);
            a.extra_roll = u32::from(t == 100);
            sim.set_args(a);
        }
        if changed == Some(t) {
            sim.input(event(t, 0, InputKind::Pressed("gust".into())))
                .unwrap();
        }
        sim.step(1);
        recorder.observe(&sim).unwrap();
        hashes.push(sim.hash());
    }
    (recorder.finish().unwrap(), hashes)
}
fn replay_check(fault: Fault) -> Result<(), String> {
    let (c, h) = scripted(600, None, fault);
    let mut r = Replay::open::<Drift>(&c, Identity::default()).map_err(|e| e.to_string())?;
    for tick in 0..=600 {
        r.step_to(Tick(tick)).map_err(|e| e.to_string())?;
        if r.sim().hash() != h[tick as usize] {
            return Err(format!("hash at {tick}"));
        }
    }
    if Capsule::decode(&c.encode()).unwrap().encode() != c.encode() {
        return Err("binary round trip".into());
    }
    if Capsule::from_text(&c.to_text().unwrap()).unwrap().encode() != c.encode() {
        return Err("text round trip".into());
    }
    if fault == Fault::None {
        eprintln!(
            "CAPSULE binary={} text={}\n{}",
            c.encode().len(),
            c.to_text().unwrap().len(),
            c.to_text()
                .unwrap()
                .lines()
                .filter(|l| l.starts_with("10 ")
                    || l.starts_with("11 ")
                    || l.starts_with("12 ")
                    || l.starts_with("100 "))
                .take(10)
                .collect::<Vec<_>>()
                .join("\n")
        );
    }
    Ok(())
}
#[test]
fn replay_records_queue_time_and_round_trips() {
    replay_check(Fault::None).unwrap();
}
#[test]
fn seeded_recorder_drop_arguments() {
    assert!(replay_check(Fault::DropArguments).is_err());
}
#[test]
fn seeded_recorder_queue_at_target() {
    assert!(replay_check(Fault::QueueAtTarget).is_err());
}

mod content_replay {
    use super::*;

    #[derive(Clone, Debug, PartialEq, Data)]
    #[data(name = "replay-test.ContentBlob")]
    struct Blob {
        #[data(owned)]
        bytes: Vec<u8>,
    }

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
    #[data(name = "replay-test.ContentArgs")]
    struct Args {
        bytes: u32,
    }

    components! { resources: [Blob] }

    struct Content;
    impl Game for Content {
        type Args = Args;

        fn registration() -> Registration {
            Registration::new()
                .list(list())
                .computed::<Blob, Args>(|args| Blob {
                    bytes: vec![0x35; args.bytes as usize],
                })
        }

        fn setup(_: &mut World, _: &Args) {}

        fn tick(_: &mut World, _: &Input, _: &Args) {}
    }

    #[test]
    fn a_capsule_plays_across_arguments_changed_after_content_was_sealed() {
        let mut live = Sim::new::<Content>(Args { bytes: 1 }, 9, Identity::default()).unwrap();
        let mut recorder = Recorder::start(&live, 1).unwrap();
        live.set_args(Args { bytes: 2 });
        live.step(1);
        recorder.observe(&live).unwrap();
        let capsule = recorder.finish().unwrap();

        let mut replay = Replay::open::<Content>(&capsule, Identity::default()).unwrap();
        replay.step_to(Tick(1)).unwrap();
        assert_eq!(replay.sim().hash(), live.hash());
        assert_eq!(replay.sim().world().resource::<Blob>().bytes.len(), 1);
    }
}
#[test]
fn ordered_frames_duplicate_occurrences_and_conflicts() {
    let mut r = Rollback::new(sim(64));
    let f = player(
        0,
        0,
        vec![
            InputKind::Released("gust".into()),
            InputKind::Pressed("gust".into()),
        ],
    );
    let mut on_time = sim(64);
    for e in f.events() {
        on_time.input(e.clone()).unwrap();
    }
    on_time.step(1);
    r.advance([f.clone()]).unwrap();
    assert_eq!(r.sim().hash(), on_time.hash());
    assert_eq!(r.receive(f).unwrap(), RollbackReport::default());
    let other = player(0, 0, vec![InputKind::Pressed("gust".into())]);
    assert!(r
        .receive(other)
        .err()
        .unwrap()
        .to_string()
        .contains("player 0"));
}
#[test]
fn replay_checks_build_and_arguments_before_setup() {
    let (c, _) = scripted(8, None, Fault::None);
    assert!(Replay::open::<Drift>(
        &c,
        Identity {
            logic: 1,
            content: 0
        }
    )
    .err()
    .unwrap()
    .to_string()
    .contains("identity"));
    let mut malformed = c.clone();
    malformed.records.insert(
        0,
        Record {
            tick: Tick(0),
            frames: vec![],
            hash: None,
            emitted: None,
            chain: 0,
        },
    );
    malformed.records[0].frames.push(Frame::Arguments {
        ordinal: 21,
        tick: Tick(0),
        events: vec![event(0, 0, InputKind::Arguments(vec![]))],
    });
    malformed.rechain();
    assert!(Replay::open::<Drift>(&malformed, Identity::default())
        .err()
        .unwrap()
        .to_string()
        .contains("arguments at tick 0"));
}
#[test]
fn search_whole_call_at_two_sizes() {
    for n in [2_000, 16_000] {
        let (a, _) = scripted(n, None, Fault::None);
        for at in [7, n / 2, n - 73] {
            let (b, _) = scripted(n, Some(at), Fault::None);
            let elapsed = std::time::Instant::now();
            let d = first_divergence::<Drift>(&a, &b, Identity::default())
                .unwrap()
                .unwrap();
            assert_eq!(d.tick, Tick(at));
            let difference = d.difference.as_ref().unwrap();
            assert!(matches!(difference.section, Section::Component(_)));
            assert!(difference.entity.is_some());
            assert!(!difference.field.is_empty());
            assert!(d.chain_comparisons <= 2 + u64::from(n.ilog2()) + 1);
            assert!(d.ticks_stepped <= 2 * CHECKPOINT_INTERVAL);
            assert!(d.ticks_folded <= 16);
            eprintln!(
                "SEARCH n={n} at={at} comparisons={} steps={} folded={} elapsed_us={}",
                d.chain_comparisons,
                d.ticks_stepped,
                d.ticks_folded,
                elapsed.elapsed().as_micros()
            );
        }
    }
}

const PULSE: CueKind = CueKind::named("replay.check.pulse");
#[derive(Clone, Copy, Default, Data)]
struct State {
    score: u64,
}
components! { saved: [], derived: [], looks: [], resources: [State], cues: [PULSE] }
pub(super) struct Ordered;
impl Game for Ordered {
    type Args = u32;
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(w: &mut World, args: &u32) {
        assert!(*args > 0, "setup needs positive arguments");
        w.insert_resource(State::default());
    }
    fn tick(w: &mut World, input: &Input, args: &u32) {
        let mut value = u64::from(*args);
        for p in 0..3 {
            let i = input.player(Player(p));
            value += u64::from(i.held("jump")) * 11
                + u64::from(i.pressed("jump")) * 7
                + u64::from(i.released("jump")) * 3;
            value += i.axis("move")[0] as u64 + i.axis("move")[1] as u64;
            for ptr in i.pointers() {
                let Pointer {
                    position,
                    view_size,
                    view,
                    phase,
                    ray,
                } = ptr;
                value += position[0] as u64
                    + position[1] as u64
                    + u64::from(view_size[0])
                    + u64::from(view_size[1])
                    + u64::from(*view);
                value += match phase {
                    PointerPhase::Down => 1,
                    PointerPhase::Move => 2,
                    PointerPhase::Up => 3,
                    PointerPhase::Cancel => 4,
                };
                if let Some(Ray { origin, direction }) = ray {
                    value += origin
                        .iter()
                        .chain(direction)
                        .map(|v| *v as u64)
                        .sum::<u64>();
                }
            }
        }
        let score = {
            let mut s = w.resource_mut::<State>();
            s.score = s.score.wrapping_mul(31).wrapping_add(value);
            s.score
        };
        w.emit("score", score);
        w.cue(PULSE, None, score);
    }
}
pub(super) fn ordered() -> Sim {
    Sim::new::<Ordered>(1, 9, Identity::default()).unwrap()
}
pub(super) fn frames(t: u64) -> Vec<Frame> {
    let mut out = vec![];
    if t.is_multiple_of(5) {
        out.push(Frame::Arguments {
            ordinal: 21,
            tick: Tick(t),
            events: vec![event(
                t,
                0,
                InputKind::Arguments(core::data::encode(&(t as u32 + 1))),
            )],
        });
    }
    for p in 0..3 {
        let pointer = InputKind::Pointer(Pointer {
            position: [t as i32, p as i32],
            view_size: [64, 128],
            view: p as u32,
            phase: match t % 4 {
                0 => PointerPhase::Down,
                1 => PointerPhase::Move,
                2 => PointerPhase::Up,
                _ => PointerPhase::Cancel,
            },
            ray: t.is_multiple_of(2).then_some(Ray {
                origin: [1, 2, 3],
                direction: [4, 5, 6],
            }),
        });
        out.push(player(
            t,
            p,
            vec![
                InputKind::Released("jump".into()),
                InputKind::Pressed("jump".into()),
                InputKind::Axis("move".into(), [t as f32, p as f32]),
                pointer.clone(),
                pointer,
            ],
        ));
    }
    out
}
fn queue(sim: &mut Sim, frames: &[Frame]) {
    for f in frames {
        for e in f.events() {
            sim.input(e.clone()).unwrap();
        }
    }
}
fn schedule(seed: u64, count: usize, fault: Fault) -> Result<(), String> {
    let n = 16u64;
    let script: Vec<_> = (0..n).map(frames).collect();
    let mut expected = ordered();
    let mut reference = vec![expected.hash()];
    let mut ed = Delivery::new(expected.lifetime());
    let mut expected_output = vec![];
    let mut peers: Vec<_> = (0..count).map(|_| Rollback::new(ordered())).collect();
    for p in &mut peers {
        p.fault = fault;
    }
    let mut deliveries: Vec<_> = peers
        .iter()
        .map(|p| Delivery::new(p.sim().lifetime()))
        .collect();
    let mut output = vec![vec![]; count];
    let delay = |t: u64, tag: u16, peer: usize| {
        seed.wrapping_add(t.wrapping_mul(17))
            .wrapping_mul(6364136223846793005)
            .rotate_left(u32::from(tag) % 64 + peer as u32)
            % 8
    };
    for now in 0..n + 7 {
        let current = script.get(now as usize).cloned().unwrap_or_default();
        queue(&mut expected, &current);
        expected.step(1);
        reference.push(expected.hash());
        expected_output.extend(
            expected
                .deliver(&mut ed, Policy::Live)
                .map_err(|e| e.to_string())?,
        );
        for (who, peer) in peers.iter_mut().enumerate() {
            for f in &current {
                if delay(now, f.tag(), who) == 0 {
                    peer.receive(f.clone()).map_err(|e| e.to_string())?;
                }
            }
            let owned = current
                .iter()
                .filter(|f| f.tag() as usize % count == who || f.tag() == 256)
                .cloned();
            peer.advance(owned).map_err(|e| e.to_string())?;
            output[who].extend(
                peer.deliver(&mut deliveries[who], Policy::Live)
                    .map_err(|e| e.to_string())?,
            );
            for t in (0..=now.min(n - 1)).rev() {
                for f in script[t as usize].iter().rev() {
                    let d = delay(t, f.tag(), who);
                    if d > 0 && t + d == now {
                        peer.receive(f.clone()).map_err(|e| e.to_string())?;
                        let duplicate = peer.receive(f.clone()).map_err(|e| e.to_string())?;
                        if duplicate != RollbackReport::default() {
                            return Err("duplicate did work".into());
                        }
                    }
                }
            }
            let (checkpoints, frames) = peer.retained();
            if checkpoints > 9 || frames > 8 {
                return Err("window grew".into());
            }
            if now >= 7 {
                let through = now - 7;
                if peer.boundary_hash(Tick(through + 1)) != reference[through as usize + 1] {
                    return Err(format!("confirmed hash differs at {through}"));
                }
                peer.confirm(Tick(through)).map_err(|e| e.to_string())?;
                output[who].extend(
                    peer.deliver(&mut deliveries[who], Policy::Live)
                        .map_err(|e| e.to_string())?,
                );
                if !peer
                    .deliver(&mut deliveries[who], Policy::Live)
                    .map_err(|e| e.to_string())?
                    .is_empty()
                {
                    return Err("repeated delivery".into());
                }
            }
        }
    }
    let expired = expected.tick();
    for _ in 0..9 {
        expected.step(1);
        reference.push(expected.hash());
        expected_output.extend(expected.deliver(&mut ed, Policy::Live).unwrap());
    }
    for (who, mut peer) in peers.into_iter().enumerate() {
        for t in n..n + 7 {
            if peer.boundary_hash(Tick(t + 1)) != reference[t as usize + 1] {
                return Err("tail hash differs".into());
            }
            peer.confirm(Tick(t)).map_err(|e| e.to_string())?;
            output[who].extend(
                peer.deliver(&mut deliveries[who], Policy::Live)
                    .map_err(|e| e.to_string())?,
            );
        }
        for _ in 0..9 {
            peer.advance([]).map_err(|e| e.to_string())?;
        }
        let kept = peer.retained();
        let refused = peer.receive(player(
            expired.0,
            0,
            vec![InputKind::Pressed("late".into())],
        ));
        if !refused.is_err_and(|e| e.to_string().contains("outside")) || peer.retained() != kept {
            return Err("outside-window frame was accepted or retained".into());
        }
        for t in expired.0..expired.0 + 9 {
            if peer.boundary_hash(Tick(t + 1)) != reference[t as usize + 1] {
                return Err("hash differs after outside-window refusal".into());
            }
            peer.confirm(Tick(t)).map_err(|e| e.to_string())?;
            output[who].extend(peer.deliver(&mut deliveries[who], Policy::Live).unwrap());
        }
        if output[who] != expected_output {
            return Err("message/cue delivery differs from on-time delivery".into());
        }
        if peer
            .receive(script[0][0].clone())
            .err()
            .is_none_or(|e| !e.to_string().contains("confirmed"))
        {
            return Err("confirmed frame accepted".into());
        }
    }
    Ok(())
}
#[test]
fn rollback_family_two_and_three_peers() {
    for seed in 0..1000 {
        schedule(seed, 2 + seed as usize % 2, Fault::None).unwrap();
        crate::input::late_pause(Fault::None, seed % 2 == 0).unwrap();
        crate::input::advance_during_stall(
            Fault::None,
            2 + seed as usize % 2,
            1 + seed / 2 % 2,
            seed as usize,
        )
        .unwrap();
    }
    eprintln!(
        "ROLLBACK schedules=1000 peers=2,3 players=3 ticks=32 confirmations=32 outputs_per_peer=64 outside_window_refusals=2500 confirmed_refusals=2500"
    );
}
#[test]
fn seeded_driver_mutations_are_refused() {
    for fault in [
        Fault::SortEvents,
        Fault::SkipRestore,
        Fault::Redeliver,
        Fault::KeepPending,
    ] {
        let result = schedule(17, 3, fault);
        assert!(result.is_err(), "seed {fault:?} escaped");
        eprintln!("SEED {fault:?}: {}", result.unwrap_err());
    }
}
#[test]
fn released_checkpoints_and_wrong_message_kinds_refuse_without_storing() {
    let mut driver = Rollback::new(ordered());
    for _ in 0..40 {
        driver.advance([]).unwrap();
    }
    let kept = driver.retained();
    assert!(driver
        .receive(player(0, 0, vec![]))
        .err()
        .unwrap()
        .to_string()
        .contains("outside"));
    assert_eq!(driver.retained(), kept);
    let before = driver.sim().hash();
    assert!(driver
        .advance([Frame::Messages {
            ordinal: 22,
            tick: Tick(40),
            events: vec![event(40, 0, InputKind::Pressed("jump".into()))]
        }])
        .err()
        .unwrap()
        .to_string()
        .contains("invalid messages frame"));
    assert_eq!(driver.sim().hash(), before);
    let args = Frame::Arguments {
        ordinal: 21,
        tick: Tick(39),
        events: vec![event(39, 0, InputKind::Arguments(vec![]))],
    };
    assert!(driver.receive(args).is_err());
    assert_eq!(driver.sim().hash(), before);
}
// The simulation's counters exist in development builds only.
#[cfg(debug_assertions)]
fn costs(bodies: u32, fault: Fault) -> Result<(), String> {
    let elapsed = std::time::Instant::now();
    let mut r = Rollback::new(sim(bodies));
    r.fault = fault;
    for _ in 0..8 {
        let before = r.sim().counters();
        let report = r.advance([]).map_err(|e| e.to_string())?;
        let after = r.sim().counters();
        if report.pages_copied != after.pages_copied() - before.pages_copied()
            || report.pages_copied != 2
            || report.bytes_copied != 10_240
        {
            return Err(format!("advance copy law: {report:?}"));
        }
    }
    let report = r
        .receive(player(1, 0, vec![InputKind::Pressed("gust".into())]))
        .map_err(|e| e.to_string())?;
    if report.resimulated_ticks != 7 || report.pages_copied != 14 || report.bytes_copied != 71_680 {
        return Err(format!("rollback copy law: {report:?}"));
    }
    eprintln!(
        "COST bodies={bodies} advance=2pages/10240bytes receive={report:?} elapsed_us={}",
        elapsed.elapsed().as_micros()
    );
    Ok(())
}
#[cfg(debug_assertions)]
#[test]
fn rollback_work_is_counted_at_two_sizes_and_excess_is_refused() {
    for n in [512, 8192] {
        costs(n, Fault::None).unwrap();
        assert!(costs(n, Fault::CopyAgain).is_err());
    }
}

fn opening(fault: Fault, kind: &str) -> bool {
    let mut original = ordered();
    let mut rec = Recorder::start(&original, 1).unwrap();
    original.step(1);
    rec.observe(&original).unwrap();
    let mut capsule = rec.finish().unwrap();
    let mut identity = Identity::default();
    match kind {
        "identity" => identity.logic = 42,
        "shapes" => capsule.header.input_shapes.push(0),
        "arguments" => {
            capsule.records[0].frames.push(Frame::Arguments {
                ordinal: 21,
                tick: Tick(0),
                events: vec![event(0, 0, InputKind::Arguments(vec![]))],
            });
            capsule.rechain();
        }
        "schema" => capsule.header.schema.push(0),
        "chance" => capsule.header.chance ^= 1,
        "rate" => capsule.header.tick_rate = 1,
        "setup" => {}
        _ => unreachable!(),
    }
    let result = catch_unwind(AssertUnwindSafe(|| {
        Replay::open_options::<Ordered>(
            &capsule,
            identity,
            crate::replay::OpenOptions {
                fault,
                ..Default::default()
            },
        )
    }));
    if kind == "setup" {
        result.is_ok_and(|r| r.is_ok())
    } else {
        result.is_ok_and(|r| r.is_err_and(|e| e.to_string().contains(kind)))
    }
}
#[test]
fn opening_refusals_and_setup_have_real_mutations() {
    for (kind, fault) in [
        ("identity", Fault::IgnoreIdentity),
        ("shapes", Fault::IgnoreShapes),
        ("arguments", Fault::AcceptArguments),
        ("setup", Fault::DefaultSetup),
        ("schema", Fault::IgnoreSchema),
        ("chance", Fault::IgnoreChance),
        ("rate", Fault::IgnoreRate),
    ] {
        assert!(opening(Fault::None, kind));
        assert!(!opening(fault, kind), "{fault:?} escaped");
    }
    for kind in ["schema", "chance", "rate"] {
        assert!(opening(Fault::None, kind));
    }
}
fn sealed(parts: Vec<crate::codec::Part>) -> Vec<u8> {
    let mut w = core::data::Writer::new();
    w.raw(crate::codec::MAGIC);
    for part in parts {
        part.write(&mut w);
    }
    crate::codec::Part {
        tag: 255,
        required: true,
        bytes: core::data::encode(&crate::capsule::digest(w.as_bytes())),
    }
    .write(&mut w);
    w.into_bytes()
}
fn format_check(fault: Fault) -> Result<(), String> {
    let capsule = Recorder::start(&ordered(), 1).unwrap().finish().unwrap();
    let mut pieces = capsule.parts();
    pieces.insert(
        4,
        crate::codec::Part {
            tag: 99,
            required: false,
            bytes: vec![1, 2, 3],
        },
    );
    let optional = sealed(pieces.clone());
    let read = Capsule::decode(&optional).map_err(|e| e.to_string())?;
    if read.encode() != optional
        || Capsule::from_text(&read.to_text().unwrap())
            .unwrap()
            .encode()
            != optional
    {
        return Err("optional bytes lost".into());
    }
    let mut suffix = optional.clone();
    let mut w = core::data::Writer::new();
    crate::codec::Part {
        tag: 99,
        required: false,
        bytes: vec![3],
    }
    .write(&mut w);
    suffix.extend(w.into_bytes());
    if Capsule::decode_with(
        &suffix,
        crate::codec::CodecOptions {
            fault,
            ..Default::default()
        },
    )
    .is_ok()
    {
        return Err("suffix accepted".into());
    }
    let mut bad_digest = optional.clone();
    *bad_digest.last_mut().unwrap() ^= 1;
    if Capsule::decode_with(
        &bad_digest,
        crate::codec::CodecOptions {
            fault,
            ..Default::default()
        },
    )
    .is_ok()
    {
        return Err("bad digest accepted".into());
    }
    pieces[4].required = true;
    if Capsule::decode(&sealed(pieces)).is_ok() {
        return Err("unknown required part accepted".into());
    }
    Ok(())
}
#[test]
fn tagged_format_integrity_and_mutations() {
    format_check(Fault::None).unwrap();
    for fault in [Fault::TrailingParts, Fault::IgnoreDigest] {
        assert!(format_check(fault).is_err());
    }
    let bytes = Recorder::start(&ordered(), 1)
        .unwrap()
        .finish()
        .unwrap()
        .encode();
    for at in 0..bytes.len() {
        assert!(Capsule::decode(&bytes[..at]).is_err());
        let mut corrupted = bytes.clone();
        corrupted[at] ^= 1;
        assert!(catch_unwind(|| Capsule::decode(&corrupted))
            .unwrap()
            .is_err());
    }
    let mut c = Recorder::start(&ordered(), 1).unwrap().finish().unwrap();
    c.starting_save = None;
    assert!(Replay::open::<Ordered>(&c, Identity::default()).is_ok());
}
fn histories(fault: Fault) -> Result<(), String> {
    let mut sim = ordered();
    let mut rec = Recorder::start(&sim, 1).unwrap();
    let mut hashes = vec![sim.hash()];
    for _ in 0..140 {
        sim.step(1);
        hashes.push(sim.hash());
        rec.observe(&sim).unwrap();
    }
    let c = rec.finish().unwrap();
    let mut r = Replay::open::<Ordered>(&c, Identity::default()).map_err(|e| e.to_string())?;
    r.fault = fault;
    for target in [129, 64, 111, 3, 140, 100] {
        r.seek(Tick(target)).map_err(|e| e.to_string())?;
        if r.sim().hash() != hashes[target as usize] {
            return Err("seek hash differs".into());
        }
    }
    let mut old = Delivery::new(r.sim().lifetime());
    if r.deliver(&mut old, Policy::Live).unwrap().len() != 200 {
        return Err("captured output lost on seek".into());
    }
    r.seek(Tick(64)).map_err(|e| e.to_string())?;
    if r.deliver(&mut old, Policy::Live).is_ok() {
        return Err("seek reused history".into());
    }
    let mut fresh = Delivery::new(r.sim().lifetime());
    if r.deliver(&mut fresh, Policy::Live).unwrap().len() != 128 {
        return Err("captured output lost on backward seek".into());
    }
    if !r.deliver(&mut fresh, Policy::Live).unwrap().is_empty() {
        return Err("captured output delivered twice".into());
    }
    r.seek(Tick(100)).unwrap();
    let mut takeover = r.take_over().unwrap();
    if takeover.deliver(&mut fresh, Policy::Live).is_ok() {
        return Err("takeover reused history".into());
    }
    let mut d = Delivery::new(takeover.lifetime());
    if takeover.deliver(&mut d, Policy::Live).unwrap().len() != 72
        || !takeover.deliver(&mut d, Policy::Live).unwrap().is_empty()
    {
        return Err("takeover output differs".into());
    }
    let mut rec = Recorder::start(&takeover, 1).unwrap();
    takeover.set_args(99u32);
    takeover.step(1);
    rec.observe(&takeover).unwrap();
    if takeover.hash() == hashes[101] {
        return Err("takeover did not diverge".into());
    }
    let c = rec.finish().unwrap();
    let mut replay = Replay::open::<Ordered>(&c, Identity::default()).unwrap();
    replay.step_to(c.end_tick()).unwrap();
    if replay.sim().hash() != takeover.hash() {
        return Err("takeover recording differs".into());
    }
    Ok(())
}
#[test]
fn seek_takeover_and_captured_output_follow_new_histories() {
    histories(Fault::None).unwrap();
    assert!(histories(Fault::DropPending).is_err());
}
pub(super) struct Quiet;
impl Game for Quiet {
    type Args = u32;
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(_: &mut World, _: &u32) {}
    fn tick(_: &mut World, _: &Input, _: &u32) {}
}
pub(super) fn quiet(n: u64, changed: Option<u64>, transient_args: bool, seed: u64) -> Capsule {
    let mut s = Sim::new::<Quiet>(1, seed, Identity::default()).unwrap();
    let mut r = Recorder::start(&s, 1).unwrap();
    r.checkpoints_every(64);
    for t in 0..n {
        if transient_args {
            if Some(t) == changed {
                s.set_args(2u32);
            }
            if t.checked_sub(1) == changed && changed.is_some() {
                s.set_args(1u32);
            }
        } else {
            if Some(t) == changed {
                s.input(event(t, 0, InputKind::Released("unused".into())))
                    .unwrap();
            }
            s.input(event(t, 0, InputKind::Pressed("unused".into())))
                .unwrap();
            s.input(event(t, 0, InputKind::Released("unused".into())))
                .unwrap();
        }
        s.step(1);
        r.observe(&s).unwrap();
    }
    r.finish().unwrap()
}
fn reconvergence(n: u64, args: bool, fault: Fault) -> Result<(), String> {
    let at = n / 2;
    let (a, b) = (quiet(n, None, args, 9), quiet(n, Some(at), args, 9));
    let mut ar = Replay::open::<Quiet>(&a, Identity::default()).unwrap();
    let mut br = Replay::open::<Quiet>(&b, Identity::default()).unwrap();
    ar.fault = fault;
    br.fault = fault;
    let d = crate::search::search(&mut ar, &mut br)
        .map_err(|e| e.to_string())?
        .ok_or("reconverged divergence missed")?;
    if d.tick != Tick(at) || d.ticks_stepped > 128 {
        return Err(format!("search tick/work differs: {d:?}"));
    }
    if args {
        if d.difference
            .as_ref()
            .is_none_or(|v| v.section != Section::Arguments)
        {
            return Err("argument difference not named".into());
        }
    } else if d.difference.is_some() || d.frames.as_ref().is_none_or(|(a, b)| a == b) {
        return Err("equal-save input difference not named".into());
    }
    eprintln!(
        "RECONVERGENCE n={n} args={args} at={at} comparisons={} steps={}",
        d.chain_comparisons, d.ticks_stepped
    );
    Ok(())
}
#[test]
fn chains_find_reconvergence_and_input_only_differences() {
    for n in [2000, 16000] {
        for args in [false, true] {
            reconvergence(n, args, Fault::None).unwrap();
        }
    }
    assert!(reconvergence(2000, true, Fault::RawHashes).is_err());
    assert!(reconvergence(16000, true, Fault::SearchFromStart).is_err());
}
#[test]
fn probe_returns_differences_and_starting_saves_are_compared_first() {
    let a = quiet(2000, None, true, 9);
    let b = quiet(2000, Some(1234), true, 9);
    let mut other = Replay::open::<Quiet>(&b, Identity::default()).unwrap();
    let found = first_divergence_against::<Quiet>(&a, &mut other, Identity::default())
        .unwrap()
        .unwrap();
    assert_eq!(found.tick, Tick(1234));
    assert_eq!(found.difference.unwrap().section, Section::Arguments);
    let b = quiet(2000, None, true, 10);
    let found = first_divergence::<Quiet>(&a, &b, Identity::default())
        .unwrap()
        .unwrap();
    assert_eq!(found.tick, Tick(0));
    assert_eq!(found.ticks_stepped, 0);
    assert_eq!(found.difference.unwrap().section, Section::Clock);
    let mut ar = Replay::open::<Quiet>(&a, Identity::default()).unwrap();
    let mut br = Replay::open::<Quiet>(&b, Identity::default()).unwrap();
    ar.fault = Fault::SkipStart;
    let incorrect = crate::search::search(&mut ar, &mut br).unwrap().unwrap();
    assert_ne!(incorrect.difference.unwrap().a, "(0, 9)");
}

pub(super) struct Panics;
impl Game for Panics {
    type Args = u32;
    fn registration() -> Registration {
        Quiet::registration()
    }
    fn setup(_: &mut World, _: &u32) {}
    fn tick(_: &mut World, _: &Input, args: &u32) {
        assert_ne!(*args, 2, "tick refused these arguments");
    }
}
fn poisoned_playback(fault: Fault) -> bool {
    let c = quiet(4, Some(2), true, 9);
    let mut r = Replay::open::<Panics>(&c, Identity::default()).unwrap();
    r.fault = fault;
    (0..2).all(|_| catch_unwind(AssertUnwindSafe(|| r.step_to(Tick(4)))).is_ok_and(|r| r.is_err()))
}
#[test]
fn playback_turns_a_poisoning_callback_into_a_stable_refusal() {
    assert!(poisoned_playback(Fault::None));
    assert!(!poisoned_playback(Fault::AllowPanic));
}

#[test]
fn prequeued_inputs_survive_recording_start_once() {
    let mut s = ordered();
    s.input(event(
        3,
        0,
        InputKind::Pointer(Pointer {
            position: [1, 2],
            view_size: [64, 64],
            view: 0,
            phase: PointerPhase::Down,
            ray: None,
        }),
    ))
    .unwrap();
    s.input(event(3, 0, InputKind::Arguments(core::data::encode(&7u32))))
        .unwrap();
    let mut rec = Recorder::start(&s, 1).unwrap();
    for _ in 0..10 {
        s.step(1);
        rec.observe(&s).unwrap();
    }
    let c = rec.finish().unwrap();
    let mut r = Replay::open::<Ordered>(&c, Identity::default()).unwrap();
    r.step_to(Tick(10)).unwrap();
    assert_eq!(r.sim().hash(), s.hash());
}

fn frame_refusals(fault: Fault) -> bool {
    let mut r = Rollback::new(ordered());
    r.fault = fault;
    let f = frames(0).pop().unwrap();
    r.advance([f.clone()]).unwrap();
    if r.receive(f.clone()).unwrap() != RollbackReport::default() {
        return false;
    }
    if r.receive(player(0, 2, vec![InputKind::Pressed("conflict".into())]))
        .is_ok()
    {
        return false;
    }
    r.confirm(Tick(0)).unwrap();
    if r.receive(f)
        .err()
        .is_none_or(|e| !e.to_string().contains("confirmed"))
    {
        return false;
    }
    for _ in 0..12 {
        r.advance([]).unwrap();
    }
    let before = r.retained();
    let refused = r
        .receive(player(1, 1, vec![]))
        .err()
        .is_some_and(|e| e.to_string().contains("outside"));
    refused && before == r.retained()
}
#[test]
fn duplicate_conflict_and_window_refusal_mutations_are_detected() {
    assert!(frame_refusals(Fault::None));
    for fault in [
        Fault::ForgetDuplicate,
        Fault::ReplaceConflict,
        Fault::AcceptConfirmed,
        Fault::KeepExpired,
    ] {
        assert!(!frame_refusals(fault), "{fault:?} escaped");
    }
}
#[test]
fn recorder_never_observes_speculation() {
    for fault in [Fault::None, Fault::RecordUnconfirmed] {
        let mut s = ordered();
        s.hold_confirmation();
        let mut r = Recorder::start(&s, 1).unwrap();
        r.fault = fault;
        s.step(1);
        assert_eq!(r.observe(&s).is_err(), fault == Fault::None);
    }
}

#[test]
fn missing_optional_checkpoints_count_all_playback_and_kept_ones_are_used() {
    let mut a = quiet(2000, None, true, 9);
    let mut b = quiet(2000, Some(1234), true, 9);
    a.checkpoints.clear();
    b.checkpoints.clear();
    let found = first_divergence::<Quiet>(&a, &b, Identity::default())
        .unwrap()
        .unwrap();
    assert_eq!(found.ticks_stepped, 2470);
    let mut ar = Replay::open::<Quiet>(&a, Identity::default()).unwrap();
    let mut br = Replay::open::<Quiet>(&b, Identity::default()).unwrap();
    ar.step_to(Tick(2000)).unwrap();
    br.step_to(Tick(2000)).unwrap();
    let found = crate::search::search(&mut ar, &mut br).unwrap().unwrap();
    assert_eq!(found.ticks_stepped, 38);
}

#[test]
fn equal_save_difference_contains_only_changed_player_frames() {
    for fault in [Fault::None, Fault::AllFrames] {
        let record = |extra| {
            let mut s = Sim::new::<Quiet>(1, 9, Identity::default()).unwrap();
            let mut r = Recorder::start(&s, 1).unwrap();
            if extra {
                s.input(event(0, 0, InputKind::Released("unused".into())))
                    .unwrap();
            }
            s.input(event(0, 0, InputKind::Pressed("unused".into())))
                .unwrap();
            s.input(event(0, 0, InputKind::Released("unused".into())))
                .unwrap();
            s.input(event(0, 1, InputKind::Axis("move".into(), [1.0, 2.0])))
                .unwrap();
            s.step(1);
            r.observe(&s).unwrap();
            r.finish().unwrap()
        };
        let mut a = Replay::open::<Quiet>(&record(false), Identity::default()).unwrap();
        a.fault = fault;
        let mut b = Replay::open::<Quiet>(&record(true), Identity::default()).unwrap();
        let d = crate::search::search(&mut a, &mut b).unwrap().unwrap();
        assert!(d.difference.is_none());
        let (left, right) = d.frames.unwrap();
        assert_eq!((left.len(), right.len()) == (1, 1), fault == Fault::None);
        assert_eq!(left[0].tag(), 256);
        assert_eq!(right[0].tag(), 256);
    }
}
#[test]
fn starting_arguments_must_match_the_header() {
    for fault in [Fault::None, Fault::IgnoreStartingArguments] {
        let mut c = Recorder::start(&ordered(), 1).unwrap().finish().unwrap();
        c.header.initial_arguments = core::data::encode(&42u32);
        let refused = Replay::open_options::<Ordered>(
            &c,
            Identity::default(),
            crate::replay::OpenOptions {
                fault,
                ..Default::default()
            },
        )
        .err()
        .is_some_and(|e| e.to_string().contains("starting arguments"));
        assert_eq!(refused, fault == Fault::None);
    }
}

#[test]
fn refused_rollback_receive_and_advance_leave_driver_unchanged() {
    let presses = |prefix: &str, count: usize| -> Vec<InputKind> {
        (0..count)
            .map(|i| InputKind::Pressed(format!("{prefix}{i}")))
            .collect()
    };

    // Case 1: Rollback::receive triggers PressLimit on a later buffered tick during catch_up.
    let mut driver = Rollback::new(ordered());
    driver.advance([]).unwrap();
    driver.advance([player(1, 0, presses("a", 128))]).unwrap();
    assert_eq!(driver.sim().tick(), Tick(2));
    let before_hash = driver.sim().hash();
    let before_retained = driver.retained();
    let before_holding = driver.sim().holding();
    assert!(driver.receive(player(0, 0, presses("b", 129))).is_err());
    assert_eq!(driver.sim().tick(), Tick(2));
    assert_eq!(driver.sim().hash(), before_hash);
    assert_eq!(driver.retained(), before_retained);
    assert_eq!(driver.sim().holding(), before_holding);
    driver.advance([]).unwrap();
    driver.advance([]).unwrap();
    assert_eq!(driver.sim().tick(), Tick(4));

    // Case 2: Rollback::advance failing inside catch_up restores frontier, frames, and sim.
    #[derive(Clone, Copy, Default, Data)]
    struct PauseArgs {
        paused: bool,
    }
    struct PauseGame;
    impl Game for PauseGame {
        type Args = PauseArgs;
        fn registration() -> Registration {
            Registration::new().pause("paused")
        }
        fn setup(_: &mut World, _: &PauseArgs) {}
        fn tick(_: &mut World, _: &Input, _: &PauseArgs) {}
    }
    let sim = Sim::new::<PauseGame>(PauseArgs::default(), 7, Identity::default()).unwrap();
    let mut stalled = Rollback::new(sim);
    let pause_frame = |tick: u64, ordinal: u64, paused: bool| Frame::Arguments {
        tick: Tick(tick),
        ordinal,
        events: vec![event(
            tick,
            0,
            InputKind::Arguments(core::data::encode(&PauseArgs { paused })),
        )],
    };
    stalled.advance([pause_frame(0, 21, true)]).unwrap();
    assert_eq!(stalled.sim().tick(), Tick(0));
    assert!(stalled.sim().is_paused());
    let before_hash = stalled.sim().hash();
    let before_retained = stalled.retained();
    let before_holding = stalled.sim().holding();
    stalled.fault = Fault::SpinOnPause;
    assert!(stalled.advance([player(1, 0, presses("q", 4))]).is_err());
    stalled.fault = Fault::None;
    assert_eq!(stalled.sim().tick(), Tick(0));
    assert_eq!(stalled.sim().hash(), before_hash);
    assert_eq!(stalled.retained(), before_retained);
    assert_eq!(stalled.sim().holding(), before_holding);
    // Frontier stayed at Tick(1), so advancing Tick(1) again and unpausing Tick(0) succeeds.
    stalled.advance([player(1, 0, presses("q", 4))]).unwrap();
    stalled.receive(pause_frame(0, 22, false)).unwrap();
    assert_eq!(stalled.sim().tick(), Tick(2));
}
