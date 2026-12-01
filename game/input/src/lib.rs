//! Host-side input by player (LLP 1183.000 F5): devices, connections, player
//! assignments, bindings, axis shaping and prompt lookup.
//!
//! Nothing here is saved or hashed, and no device, connection or binding identity
//! reaches `exact_game_core::InputEvent`.

#![forbid(unsafe_code)]
#![allow(unexpected_cfgs)]

mod bindings;
mod control;
mod errors;
mod hub;
mod index;
mod refusal;

pub use bindings::{AxisConfig, BindingError, Bindings, BindingsFault, Composite};
pub use control::{
    AxisSource, CompositeKeys, ConnectionId, Control, Device, DeviceKind, GamepadAxis,
    GamepadButton, PointerButton, Prompt, RawEvent, Wheel, POINTER_MOTION,
};
pub use errors::RefusalFault;
pub use hub::{quantize, Hub, HubError, HubFault, AXIS_STEP};
#[cfg(test)]
mod validation_tests;
