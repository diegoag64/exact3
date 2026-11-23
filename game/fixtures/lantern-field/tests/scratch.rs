use exact_game_core::{InputEvent, InputKind, Player, Tick};
use exact_game_lantern_field::{start, Args};
use exact_game_replay::{Frame, Rollback};

#[test]
fn delayed_input_rolls_back_with_kept_scratch() {
    let make = || Rollback::new(start(Args::default(), 73));
    let (mut on_time, mut late) = (make(), make());
    let frame = Frame::Player {
        ordinal: 256,
        tick: Tick(2),
        player: Player(0),
        events: vec![InputEvent {
            at: Tick(2),
            player: Player(0),
            kind: InputKind::Pressed("right".into()),
        }],
    };
    for tick in 0..6 {
        on_time
            .advance(if tick == 2 {
                vec![frame.clone()]
            } else {
                vec![]
            })
            .unwrap();
        late.advance([]).unwrap();
    }
    late.receive(frame).unwrap();
    assert_eq!(late.sim().hash(), on_time.sim().hash());
}

#[test]
#[cfg(debug_assertions)]
fn a_school_tick_has_the_same_hash_with_default_scratch() {
    start(Args::default(), 73).prove_scratch(8).unwrap();
}
