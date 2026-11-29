//! Development messages retain ordinary input semantics and refuse unmarked recordings.
#![cfg(any(debug_assertions, exact_game_development))]
use exact_game_core::*;

#[development_commands]
#[derive(Clone, Copy, Debug, PartialEq, Data)]
enum Tools {
    Set(#[hint(0..=24, step = 1)] u32),
}

#[derive(Clone, Copy, Default, PartialEq, Data)]
struct Value(u32);
components! { resources: [Value] }

#[derive(Clone, Copy, Default, PartialEq, Data)]
struct Args {
    paused: bool,
}
struct Empty;
impl Game for Empty {
    type Args = Args;
    fn registration() -> Registration {
        Registration::new().list(list()).pause("paused")
    }
    fn setup(w: &mut World, _: &Args) {
        w.insert_resource(Value::default());
    }
    fn tick(w: &mut World, input: &Input, _: &Args) {
        for message in input.messages().iter().filter(|m| m.topic == "ordinary") {
            w.resource_mut::<Value>().0 = message.value::<u32>().unwrap();
        }
        for command in input.development::<Tools>() {
            let Tools::Set(value) = command.expect("checked command");
            w.resource_mut::<Value>().0 = value;
        }
    }
}
fn sim() -> Sim {
    Sim::new::<Empty>(Args::default(), 7, Identity::default()).unwrap()
}

#[test]
fn a_command_is_pending_hashed_saved_paused_and_replayed() {
    let mut s = sim();
    s.hold_confirmation();
    let before = s.hash();
    s.input(development::event(Tick(0), Tools::Set(18)))
        .unwrap();
    assert_ne!(s.hash(), before);
    let save = s.save();
    let mut loaded = Sim::load::<Empty>(&save).unwrap();
    assert_eq!(loaded.hash(), s.hash());
    let checkpoint = s.checkpoint();
    s.step(1);
    loaded.step(1);
    assert_eq!(s.world().resource::<Value>().0, 18);
    assert_eq!(s.hash(), loaded.hash());
    s.restore(&checkpoint).unwrap();
    s.step(1);
    assert_eq!(s.hash(), loaded.hash());
    s.set_args(Args { paused: true });
    s.input(development::event(s.tick(), Tools::Set(23)))
        .unwrap();
    let tick = s.tick();
    s.step(8);
    assert_eq!(s.tick(), tick);
    assert_eq!(s.world().resource::<Value>().0, 18);
    s.set_args(Args { paused: false });
    s.step(1);
    assert_eq!(s.world().resource::<Value>().0, 23);
}

#[test]
fn capsule_tracing_refuses_commands_but_rollback_tracing_keeps_them() {
    let mut s = sim();
    let trace = s.record_inputs();
    s.input(development::event(s.tick(), Tools::Set(18)))
        .unwrap();
    assert_eq!(s.inputs_queued(0).unwrap().len(), 1);
    drop(trace);
    assert!(s.record_capsule_inputs().is_err());
    s.step(1);
    let trace = s.record_capsule_inputs().unwrap();
    let before = s.save();
    let error = s
        .input(development::event(s.tick(), Tools::Set(23)))
        .unwrap_err();
    assert_eq!(error.to_string(), "E0761: development commands cannot be recorded until capsules mark them; stop recording first");
    assert_eq!(s.save(), before);
    assert!(s.inputs_queued(0).unwrap().is_empty());
    drop(trace);
    s.input(development::event(s.tick(), Tools::Set(23)))
        .unwrap();
}

fn frame(at: u64, event: InputEvent) -> exact_game_replay::Frame {
    exact_game_replay::Frame::Messages {
        tick: Tick(at),
        ordinal: at,
        events: vec![event],
    }
}

#[test]
fn late_input_replays_an_executed_command_across_each_later_tick() {
    use exact_game_replay::Rollback;
    let command = || development::event(Tick(2), Tools::Set(18));
    let late = || InputEvent {
        at: Tick(1),
        player: Player(0),
        kind: InputKind::Message(Inbound {
            topic: "ordinary".into(),
            payload: data::encode(&7u32),
        }),
    };
    for pending in 0..3 {
        let start = || {
            let mut s = sim();
            if pending != 0 {
                s.input(command()).unwrap();
                if pending == 1 {
                    s.hold_confirmation();
                    let checkpoint = s.checkpoint();
                    s.step(1);
                    s.restore(&checkpoint).unwrap();
                } else {
                    s = Sim::load::<Empty>(&s.save()).unwrap();
                }
            }
            s
        };
        for arrival in 3..8 {
            let mut reference = Rollback::new(start());
            let mut delayed = Rollback::new(start());
            for at in 0..9 {
                let commands = if at == 2 && pending == 0 {
                    vec![frame(at, command())]
                } else {
                    vec![]
                };
                let mut on_time = commands.clone();
                if at == 1 {
                    on_time.push(frame(at, late()));
                }
                reference.advance(on_time).unwrap();
                delayed.advance(commands).unwrap();
                if at + 1 == arrival {
                    let report = delayed.receive(frame(1, late())).unwrap();
                    assert_eq!(report.resimulated_ticks, arrival - 1);
                }
                if at + 1 >= arrival {
                    assert_eq!(
                        delayed.sim().hash(),
                        reference.sim().hash(),
                        "pending={pending}, arrival={arrival}, tick={at}"
                    );
                    assert_eq!(delayed.sim().world().resource::<Value>().0, 18);
                }
            }
        }
    }
}

#[test]
fn sending_a_reserved_message_reports_a_recording_refusal_without_panicking() {
    let mut sim = sim();
    let _recording = sim.record_capsule_inputs().unwrap();
    let before = sim.save();
    let answer = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        sim.send(development::PREFIX, 1u32)
    }));
    assert!(matches!(answer, Ok(Err(Refused::Content(e))) if e.data.code == "E0761"));
    assert_eq!(sim.save(), before);
}

#[test]
fn a_recording_refuses_a_checkpoint_from_a_command_input_log() {
    let mut s = sim();
    s.hold_confirmation();
    let log = s.record_inputs();
    s.input(development::event(Tick(0), Tools::Set(18)))
        .unwrap();
    let held = s.checkpoint();
    s.step(1);
    drop(log);
    let _recording = s.record_capsule_inputs().unwrap();
    let before = s.save();
    let answer = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| s.restore(&held)));
    assert!(matches!(answer, Ok(Err(Refused::RestoreOtherRecording))));
    assert_eq!(s.save(), before);
    assert!(s.inputs_queued(0).unwrap().is_empty());
}
