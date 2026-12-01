mod support;
use exact_game_core::{data, InputEvent, InputKind, Player};
use exact_game_greybox::Args;
use exact_game_session::{DeviceEvent, Session};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Event {
    Motion,
    Grant,
    Pause,
    Play,
    Future,
    Zero,
    Tick,
    Save,
    Load,
    Rewind,
}
use Event::*;
const EVENTS: [Event; 10] = [
    Motion, Grant, Pause, Play, Future, Zero, Tick, Save, Load, Rewind,
];

#[derive(Clone, Copy, Default)]
struct State {
    paused: bool,
    future: bool,
    motion: u32,
    wheel: u32,
}

fn pause(s: &mut Session, event: Event) {
    let at = s.next_tick().unwrap().0 + u64::from(event == Future);
    let args = Args {
        paused: event != Play,
        ..Args::default()
    };
    s.input(InputEvent {
        at: exact_game_core::Tick(at),
        player: Player(0),
        kind: InputKind::Arguments(data::encode(&args)),
    })
    .unwrap();
}

fn walk(word: &[Event], omit_pause: bool) {
    let mut s = support::session(Args::default());
    let mut bindings = exact_game_greybox::bindings();
    bindings
        .bind_action(Player(0), "cycle", "WheelDown")
        .unwrap();
    s.rebind(bindings).unwrap();
    let mut state = State::default();
    let mut granted = true;
    s.device(DeviceEvent::PointerLock(true)).unwrap();
    let mut saved = (s.save().unwrap(), state);
    s.hold().unwrap();
    let mut checkpoint = state;
    for (at, e) in word.iter().enumerate() {
        match e {
            Grant => {
                s.device(DeviceEvent::PointerLock(true)).unwrap();
                granted = !state.paused;
            }
            Motion => {
                s.device(DeviceEvent::Motion([100.0, 0.0])).unwrap();
                s.device(DeviceEvent::Wheel([0.0, 0.25])).unwrap();
                if granted {
                    state.motion += 1;
                    state.wheel += 1;
                }
            }
            Pause | Play | Future => {
                if !omit_pause || *e != Pause {
                    pause(&mut s, *e);
                }
                if *e == Future {
                    state.future = true;
                } else {
                    state.paused = *e == Pause;
                }
            }
            Zero | Tick => {
                s.advance(u64::from(*e == Tick)).unwrap();
                if *e == Tick && !state.paused {
                    state.motion = 0;
                    state.wheel %= 4;
                    state.paused = state.future;
                    state.future = false;
                }
            }
            Save => {
                saved = (s.save().unwrap(), state);
                s.hold().unwrap();
                checkpoint = state;
            }
            Load => {
                s.load(&saved.0).unwrap();
                state = saved.1;
                state.wheel = 0;
                state.motion = 0;
                granted = false;
                s.hold().unwrap();
                checkpoint = state;
            }
            Rewind => {
                s.rewind().unwrap();
                state = checkpoint;
                state.wheel = 0;
                state.motion = 0;
                granted = false;
            }
        }
        if state.paused {
            state.motion = 0;
            state.wheel = 0;
            granted = false;
        }
        // Probe a copy of this history by advancing the last turn. The resolved axis
        // distinguishes queued motion from a grant that merely admits later callbacks.
        if at + 1 == word.len() && !state.paused {
            let recording = s.sim().unwrap().record_inputs();
            s.device(DeviceEvent::PointerLock(true)).unwrap();
            s.device(DeviceEvent::Wheel([0., 0.75])).unwrap();
            s.advance(1).unwrap();
            let sim = s.sim().unwrap();
            let steps = sim
                .inputs_queued(0)
                .unwrap()
                .iter()
                .filter(|(_, e)| matches!(&e.kind, InputKind::Pressed(n) if n == "cycle"))
                .count();
            assert_eq!(
                steps,
                usize::from(state.wheel > 0),
                "law 3 wheel residue: {word:?}"
            );
            drop(recording);
            let look = s
                .sim()
                .unwrap()
                .holding()
                .into_iter()
                .find_map(|e| match e.kind {
                    InputKind::Axis(name, v) if name == "look" => Some(v),
                    _ => None,
                })
                .unwrap_or_default();
            assert_eq!(look, [state.motion as f32 * 0.25, 0.], "law 3: {word:?}");
        }
    }
}

#[test]
fn travel_model() {
    for first in EVENTS {
        for second in EVENTS {
            walk(&[first, second], false);
        }
    }
    for word in [
        [Motion, Future, Tick, Play, Motion],
        [Motion, Save, Pause, Rewind, Motion],
        [Motion, Pause, Save, Play, Load],
        [Motion, Save, Tick, Load, Motion],
    ] {
        walk(&word, false);
    }
}

#[test]
fn pause_between_advances_discards_the_quarter_radian_turn() {
    let mut s = support::session(Args::default());
    s.device(DeviceEvent::PointerLock(true)).unwrap();
    s.device(DeviceEvent::Motion([100.0, 0.0])).unwrap();
    pause(&mut s, Pause);
    pause(&mut s, Play);
    s.advance(1).unwrap();
    assert_eq!(s.next_tick(), Some(exact_game_core::Tick(1)));
    let axis = s
        .sim()
        .unwrap()
        .holding()
        .into_iter()
        .find_map(|e| match e.kind {
            InputKind::Axis(name, v) if name == "look" => Some(v),
            _ => None,
        })
        .unwrap_or_default();
    assert_eq!(axis, [0.0; 2]);
    walk(&[Motion, Pause, Play, Tick, Motion], false);
}

#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "law 3")]
fn omitting_the_pause_keeps_travel() {
    walk(&[Motion, Pause, Play, Motion], true);
}
