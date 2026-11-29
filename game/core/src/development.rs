//! Development messages, their delivery refusal and their typed tick reader (LLP 1183.012 V12).
#![allow(unexpected_cfgs)]
use crate::{data::refusal::Fragment, InputEvent, InputKind};

/// The only reserved development topic prefix. A delivery compares its words without text.
pub const PREFIX: &str = "exact.dev/";
/// Commands require debug assertions or an explicit development cfg, on every target.
pub const DELIVERY: bool = !cfg!(any(debug_assertions, exact_game_development));

/// Whether this topic belongs to development, with a fixed number of byte comparisons.
pub fn topic_reserved(topic: &str) -> bool {
    const WORD: u64 = {
        let p = PREFIX.as_bytes();
        u64::from_le_bytes([p[0], p[1], p[2], p[3], p[4], p[5], p[6], p[7]])
    };
    let bytes = topic.as_bytes();
    bytes.len() >= PREFIX.len()
        && u64::from_le_bytes(bytes[..8].try_into().unwrap()) == WORD
        && bytes[8] == PREFIX.as_bytes()[8]
        && bytes[9] == PREFIX.as_bytes()[9]
}

/// Whether an input carries a reserved topic, regardless of its payload.
pub fn reserved(event: &InputEvent) -> bool {
    matches!(&event.kind, InputKind::Message(message) if topic_reserved(&message.topic))
}

/// Refuses development input in an unmarked capsule, including bytes supplied by a reader.
pub fn capsule_input(event: &InputEvent) -> Result<(), Fragment> {
    if reserved(event) {
        return Err(if DELIVERY { delivery() } else { recording() });
    }
    Ok(())
}

macro_rules! refusals {
    ($( $name:ident() = $code:literal : $message:literal; )*) => {
        $( pub(crate) fn $name() -> Fragment {
            #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
            { Fragment::new(if DELIVERY { $code.into() } else { $message.into() }, $code, vec![]) }
            #[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
            { Fragment::delivery($code, vec![]) }
        } )*
    };
}
refusals! {
    delivery() = "E0760": "E0760: a delivery refuses development commands; use a development build";
    recording() = "E0761": "E0761: development commands cannot be recorded until capsules mark them; stop recording first";
}

#[exact_game_derive::development_only]
pub use crate::data::DevelopmentCommands;

/// The reserved topic of this declaration. Absent from deliveries.
#[exact_game_derive::development_only]
pub fn topic<T: DevelopmentCommands>() -> String {
    [PREFIX, T::NAME].concat()
}

/// Queues the declaration's canonical bytes through the ordinary input door.
#[exact_game_derive::development_only]
pub fn event<T: DevelopmentCommands>(at: crate::Tick, command: T) -> InputEvent {
    InputEvent {
        at,
        player: crate::Player(0),
        kind: InputKind::Message(crate::Inbound {
            topic: topic::<T>(),
            payload: crate::data::encode(&command),
        }),
    }
}

#[exact_game_derive::development_only]
impl crate::Input {
    /// Commands this tick admits, in message order; malformed payloads are returned as refusals.
    pub fn development<'a, T: DevelopmentCommands + 'a>(
        &'a self,
    ) -> impl Iterator<Item = Result<T, crate::data::DecodeError>> + 'a {
        self.messages()
            .iter()
            .filter(|m| m.topic.strip_prefix(PREFIX) == Some(T::NAME))
            .map(crate::Inbound::value::<T>)
    }
}
