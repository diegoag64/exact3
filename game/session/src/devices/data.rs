//! The plain data a host gives the device rules and keeps of them: a device event,
//! and what is held as a save's resume data keeps it, with how a raw event leaves
//! it, how a hub is told it again, and how resume data is checked.
use super::{pad, pad_absent, pad_joined, KEYS, MOUSE};
use crate::{Refusal, Session};
use exact_game_core::{Player, Pointer, PointerPhase as Phase, ViewId};
use exact_game_input::{ConnectionId, Control, Hub, RawEvent};
use exact_game_input::{GamepadAxis, GamepadButton, PointerButton};

/// One event of a device, as a host reads it: plain data, never saved or hashed.
#[derive(Clone, Debug, PartialEq)]
pub enum DeviceEvent {
    /// A key by its W3C `code` name (`KeyW`, `Space`), and whether it went down.
    Key(String, bool),
    /// A pointer button, and whether it went down.
    Button(PointerButton, bool),
    Pointer(At),
    /// Gamepad `index`'s event.
    Pad(u32, Pad),
    /// Focus gained or lost: a loss releases everything held.
    Focus(bool),
}

/// The pointer over view `view`: at `at` in the host's pixels, the view's top left
/// at `origin` in them, and `ratio` of them a point (a window's scale; a page's CSS
/// pixels are points, so 1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct At {
    pub view: ViewId,
    pub at: [f64; 2],
    pub origin: [f64; 2],
    pub ratio: f64,
    pub phase: Phase,
}

/// A gamepad's event: joined to a player, left, a button, or an axis's value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pad {
    Joined(Player),
    Left,
    Button(GamepadButton, bool),
    Axis(GamepadAxis, f32),
}

/// What the device rules hold, one entry each, as they last read it: what a save's
/// resume data keeps so that a load knows it. Pads are listed in the order they
/// joined, each before what it holds. Resume data written before pads were held
/// lists none, and resumes none.
#[derive(Clone, Debug, PartialEq)]
pub enum Held {
    Key(String),
    Button(PointerButton),
    /// The pointer's contact as last read: its position and its view's size, in
    /// sixty-fourths of a point.
    Contact(Pointer),
    /// Gamepad `index`, joined to a player.
    Pad(u32, Player),
    /// A button of gamepad `index` held down.
    PadButton(u32, GamepadButton),
    /// An axis of gamepad `index` away from zero, at its last raw value.
    PadAxis(u32, GamepadAxis, f32),
}

impl Held {
    /// What a raw event of connection `id` leaves held, and whether it is held;
    /// none for a pointer, whose contact is kept apart.
    pub(super) fn read(id: ConnectionId, raw: &RawEvent) -> Option<(Held, bool)> {
        let index = id.0.saturating_sub(pad(0).0) as u32;
        Some(match raw {
            RawEvent::Key { code, down } => (Held::Key(code.clone()), *down),
            RawEvent::PointerButton { button, down } => (Held::Button(*button), *down),
            RawEvent::GamepadButton { button, down } => (Held::PadButton(index, *button), *down),
            RawEvent::GamepadAxis { axis, value } => {
                let away = value.is_finite() && *value != 0.0;
                (Held::PadAxis(index, *axis, *value), away)
            }
            RawEvent::Pointer(_) => return None,
        })
    }

    /// Whether `self` is the control `other` is, an axis at any value.
    pub(super) fn same(&self, other: &Held) -> bool {
        match (self, other) {
            (Held::PadAxis(i, a, _), Held::PadAxis(j, b, _)) => (i, a) == (j, b),
            _ => self == other,
        }
    }

    /// The pad this is of, joined or held.
    pub(super) fn pad(&self) -> Option<u32> {
        match self {
            Held::Pad(i, _) | Held::PadButton(i, _) | Held::PadAxis(i, ..) => Some(*i),
            _ => None,
        }
    }

    /// The event that tells a hub this is held: a contact as begun where it was
    /// last read, since a hub opens a contact only on its down. None for a pad's
    /// joining, which is no event.
    pub(super) fn told(&self, as_read: bool) -> Option<(ConnectionId, RawEvent)> {
        Some(match self.clone() {
            Held::Key(code) => (KEYS, RawEvent::Key { code, down: true }),
            Held::Button(button) => (MOUSE, RawEvent::PointerButton { button, down: true }),
            Held::Contact(pointer) if as_read => (MOUSE, RawEvent::Pointer(pointer)),
            Held::Contact(pointer) => {
                let phase = Phase::Down;
                (MOUSE, RawEvent::Pointer(Pointer { phase, ..pointer }))
            }
            Held::PadButton(i, button) => (pad(i), RawEvent::GamepadButton { button, down: true }),
            Held::PadAxis(i, axis, value) => (pad(i), RawEvent::GamepadAxis { axis, value }),
            Held::Pad(..) => return None,
        })
    }

    /// Whether `hub` still holds this after a rebinding, which lets go of what it
    /// no longer binds as it was.
    pub(super) fn kept(&self, hub: &Hub) -> bool {
        match self {
            Held::Key(code) => hub.down(KEYS, &Control::Key(code.clone())),
            Held::Button(button) => hub.down(MOUSE, &Control::PointerButton(*button)),
            Held::PadButton(i, button) => hub.down(pad(*i), &Control::GamepadButton(*button)),
            Held::PadAxis(i, axis, _) => hub.axis(pad(*i), *axis) != 0.0,
            Held::Contact(_) | Held::Pad(..) => true,
        }
    }
}

/// Refuses resume data that joins a pad twice, or holds a control of a pad it has
/// not joined before.
pub(super) fn check(held: &[Held]) -> Result<(), Refusal> {
    let mut joined = vec![];
    for held in held {
        match (held, held.pad()) {
            (Held::Pad(i, _), _) if joined.contains(i) => return Err(pad_joined(*i)),
            (Held::Pad(i, _), _) => joined.push(*i),
            (_, Some(i)) if !joined.contains(&i) => return Err(pad_absent(i)),
            _ => {}
        }
    }
    Ok(())
}

impl Session {
    /// The bindings the hub has visited since the rules were installed, in a
    /// development build: the work its events cost.
    #[cfg(debug_assertions)]
    pub fn binding_visits(&self) -> usize {
        self.rules_ref()
            .map_or(0, |rules| rules.hub.binding_visits())
    }
}
