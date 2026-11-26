use exact_game_core::*;
struct Empty;
impl Game for Empty {
    type Args = u32;
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(_: &mut World, _: &u32) {}
    fn tick(_: &mut World, _: &Input, _: &u32) {}
}
#[test]
fn queued_inputs_keep_enqueue_tick_target_order_and_restore_cursor() {
    let mut sim = Sim::new::<Empty>(1, 0, Identity::default()).unwrap();
    sim.hold_confirmation();
    let _recording = sim.record_inputs();
    let event = InputEvent {
        at: Tick(4),
        player: Player(2),
        kind: InputKind::Pressed("jump".into()),
    };
    sim.input(event.clone()).unwrap();
    let checkpoint = sim.checkpoint();
    sim.step(1);
    sim.set_args(2u32);
    assert_eq!(
        sim.inputs_queued(0).unwrap(),
        &[
            (Tick(0), event.clone()),
            (
                Tick(1),
                InputEvent {
                    at: Tick(1),
                    player: Player(0),
                    kind: InputKind::Arguments(data::encode(&2u32))
                }
            )
        ]
    );
    assert_eq!(sim.inputs_queued(1).unwrap().len(), 1);
    let stale = sim.input_cursor();
    sim.restore(&checkpoint).unwrap();
    assert_eq!(sim.inputs_queued(0).unwrap(), &[(Tick(0), event)]);
    assert!(sim.inputs_queued(stale).unwrap_err().contains("beginning"));
    assert!(checkpoint.open().inputs_queued(0).unwrap().is_empty());
    assert!(Sim::load::<Empty>(&sim.save())
        .unwrap()
        .inputs_queued(0)
        .unwrap()
        .is_empty());
    assert!(sim
        .input(InputEvent {
            at: Tick(0),
            player: Player(0),
            kind: InputKind::Arguments(vec![])
        })
        .is_err());
    assert_eq!(sim.inputs_queued(0).unwrap().len(), 1);
}

#[test]
fn a_new_recording_excludes_an_earlier_recorders_snapshot() {
    for has_input in [false, true] {
        let mut s = Sim::new::<Empty>(1, 0, Identity::default()).unwrap();
        s.hold_confirmation();
        let first = s.record_inputs();
        if has_input {
            s.input(InputEvent {
                at: Tick(4),
                player: Player(0),
                kind: InputKind::Pressed("jump".into()),
            })
            .unwrap();
        }
        let checkpoint = s.checkpoint();
        drop(first);
        let _second = s.record_inputs();
        s.step(1);
        s.set_args(2u32);
        let state = |s: &Sim| {
            (
                s.tick(),
                s.hash(),
                s.save(),
                s.world().revision(),
                s.input_cursor(),
            )
        };
        let before = state(&s);
        assert!(matches!(
            s.restore(&checkpoint),
            Err(Refused::RestoreOtherRecording)
        ));
        assert_eq!(state(&s), before);
    }
}
