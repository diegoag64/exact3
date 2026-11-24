//! One script of device events, and the inputs the fixture's bindings make of it:
//! keys, a key held across a loss of focus, a contact dragged and cancelled, a
//! gamepad's stick through its dead zone, a rebinding with a control held, and a
//! gamepad that leaves while holding. The session's check runs it directly; the
//! window host's runs it through its own event path and compares.
#![allow(dead_code)]

use exact_game_core::{InputEvent, InputKind, Player, Pointer, PointerPhase, Tick, ViewId};
use exact_game_input::AxisConfig;
use exact_game_session::{At, DeviceEvent as D};
use exact_game_session::{Bindings, GamepadAxis, GamepadButton, Pad};

/// The view the script points at: 544 points a side, at two pixels a point.
pub const VIEW: ViewId = ViewId(0);
pub const POINTS: [f32; 2] = [544.0, 544.0];
pub const SCALE: f32 = 2.0;
/// Where a page's canvas sits from the page's origin, in CSS pixels.
pub const ORIGIN: [f64; 2] = [8.0, 16.0];

/// One step: a device's event, or new bindings.
#[derive(Clone, Debug)]
pub enum Step {
    Device(D),
    Rebind(Bindings),
}

/// The fixture's bindings, with a stick that steers through a quarter's dead zone
/// and the pad's south button bound to `gust` too.
pub fn bindings() -> Bindings {
    let mut bindings = rebound();
    bindings
        .bind_action(Player(0), "gust", "GamepadSouth")
        .unwrap();
    bindings
}

/// The bindings the script rebinds to: the south button bound to nothing.
pub fn rebound() -> Bindings {
    let mut bindings = exact_game_drift::bindings();
    let axis = AxisConfig::new(0.25, 1.0).unwrap();
    let stick = bindings.bind_axis(Player(0), "steer", "GamepadLeftStick", axis);
    stick.unwrap();
    bindings
}

/// A pointer as a page sends it: CSS pixels from the page's origin, with its
/// canvas's top left there, at one CSS pixel a point.
pub fn page(points: [f64; 2], phase: PointerPhase) -> D {
    let at = [points[0] + ORIGIN[0], points[1] + ORIGIN[1]];
    let (view, origin, ratio) = (VIEW, ORIGIN, 1.0);
    D::Pointer(At {
        view,
        at,
        origin,
        ratio,
        phase,
    })
}

/// Each tick's steps, in order; the world ticks once after each listed tick.
pub fn script() -> Vec<(u64, Step)> {
    use PointerPhase::{Cancel, Down, Move};
    let key = |code: &str, down| Step::Device(D::Key(code.into(), down));
    let pad = |event| Step::Device(D::Pad(0, event));
    let pointer = |points, phase| Step::Device(page(points, phase));
    let stick = |x| pad(Pad::Axis(GamepadAxis::LeftX, x));
    vec![
        (0, key("KeyD", true)),
        (1, key("KeyD", false)),
        (2, key("KeyA", true)),
        (3, Step::Device(D::Focus(false))),
        (3, Step::Device(D::Focus(true))),
        (4, key("KeyA", false)),
        (5, pointer([100.5, 49.5], Down)),
        (6, pointer([-1.0 / 128.0, 0.5], Move)),
        (7, pointer([5.0, 10.0], Cancel)),
        (8, pad(Pad::Joined(Player(0)))),
        (8, stick(0.2)),
        (9, stick(0.75)),
        (10, pad(Pad::Button(GamepadButton::South, true))),
        (11, Step::Rebind(rebound())),
        (12, key("KeyD", true)),
        (13, pad(Pad::Left)),
        (14, key("KeyD", false)),
    ]
}

/// What the script admits, by the bindings' definition: each press and release at
/// the tick it came, a focus loss releasing the held key, a pointer in
/// sixty-fourths of a point with a half toward positive infinity, the stick's
/// value outside its dead zone scaled to the rest of its travel and quantized to
/// 1/256, and a rebinding and a leaving pad releasing what they held.
pub fn expected() -> Vec<InputEvent> {
    let at = |tick, kind| InputEvent {
        at: Tick(tick),
        player: Player(0),
        kind,
    };
    let pressed = |tick, name: &str| at(tick, InputKind::Pressed(name.into()));
    let released = |tick, name: &str| at(tick, InputKind::Released(name.into()));
    let pointer = |tick, position, phase| {
        let view_size = [544 * 64; 2];
        let ray = None;
        let pointer = Pointer {
            position,
            view_size,
            view: 0,
            phase,
            ray,
        };
        at(tick, InputKind::Pointer(pointer))
    };
    let steer = |tick, x| at(tick, InputKind::Axis("steer".into(), [x, 0.0]));
    vec![
        pressed(0, "right"),
        released(1, "right"),
        pressed(2, "left"),
        released(3, "left"),
        pointer(5, [6432, 3168], PointerPhase::Down),
        pointer(6, [0, 32], PointerPhase::Move),
        pointer(7, [320, 640], PointerPhase::Cancel),
        steer(9, 171.0 / 256.0),
        pressed(10, "gust"),
        released(11, "gust"),
        pressed(12, "right"),
        steer(13, 0.0),
        released(14, "right"),
    ]
}
