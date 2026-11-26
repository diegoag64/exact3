use exact_game_bridge::{Args, CounterGame};
use exact_game_core::{data, Inbound, InputEvent, InputKind, Player, Tick};
use exact_game_web::{bridge_holding, Session};

#[test]
fn paused_messages_wait_until_a_tick_consumes_them() {
    let mut session = Session::new(1, 1);
    session.bytes = data::encode(&Args {
        names: 1,
        paused: true,
        ..Args::default()
    });
    session.bytes.extend(0u64.to_le_bytes());
    assert_eq!(session.make::<CounterGame>(), 0);
    for _ in 0..64 {
        session.bytes = data::encode(&InputEvent {
            at: Tick(session.next_tick()),
            player: Player(0),
            kind: InputKind::Message(Inbound {
                topic: "add".into(),
                payload: data::encode(&exact_game_bridge::Delta { amount: 1 }),
            }),
        });
        assert_eq!(session.input(), 0);
    }
    for _ in 0..10 {
        assert_eq!(session.advance(1), 0);
        assert_eq!(session.next_tick(), 0);
        assert_eq!(bridge_holding(&mut session), 0);
        let held = data::decode::<Vec<InputEvent>>(&session.output).unwrap();
        assert_eq!(held.len(), 64);
    }
    session.bytes = data::encode(&InputEvent {
        at: Tick(0),
        player: Player(0),
        kind: InputKind::Arguments(data::encode(&Args {
            names: 1,
            ..Args::default()
        })),
    });
    assert_eq!(session.input(), 0);
    assert_eq!(session.advance(1), 0);
    assert_eq!(session.next_tick(), 1);
    assert_eq!(bridge_holding(&mut session), 0);
    assert!(data::decode::<Vec<InputEvent>>(&session.output)
        .unwrap()
        .is_empty());
}
