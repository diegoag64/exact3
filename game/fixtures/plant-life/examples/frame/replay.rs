//! The played garden without a host reload: its renderer keeps the whole history.
use exact_game_core::{data, Inbound, InputEvent, InputKind, Player, ViewId};
use exact_game_plant_life::{
    play::{self, Play},
    GardenClock, Weather, COMMAND,
};
use exact_game_session::Session;

fn input(s: &mut Session, kind: InputKind) {
    s.input(InputEvent {
        at: s.next_tick().unwrap(),
        player: Player(0),
        kind,
    })
    .unwrap();
}

pub fn grown(s: &mut Session) {
    let mut middle = false;
    for step in play::session() {
        if matches!(step, Play::Hold("west", _)) && !middle {
            middle = true;
            s.advance(20).unwrap();
            input(s, InputKind::Pressed("water".into()));
            input(s, InputKind::Released("water".into()));
            s.advance(25).unwrap();
        }
        match step {
            Play::Tap(action) => {
                input(s, InputKind::Pressed(action.into()));
                input(s, InputKind::Released(action.into()));
                s.advance(1).unwrap();
            }
            Play::Hold(action, ticks) => {
                input(s, InputKind::Pressed(action.into()));
                s.advance(ticks).unwrap();
                input(s, InputKind::Released(action.into()));
            }
            Play::Send(command) => {
                input(
                    s,
                    InputKind::Message(Inbound {
                        topic: COMMAND.into(),
                        payload: data::encode(&command),
                    }),
                );
                s.advance(1).unwrap();
            }
            Play::Wait(ticks) => s.advance(ticks).unwrap(),
        }
        s.frame(ViewId(0), 1.0).expect("the step's frame");
    }
    assert_eq!(s.hash().unwrap(), 0xc264_7201_266a_abb3);
    s.read(|sim| {
        let read = sim.world();
        println!(
            "grown garden time {}, weather {:?}",
            read.tick().0 + read.resource::<GardenClock>().away,
            read.resource::<Weather>().sky
        );
    })
    .unwrap();
}
