//! Refusal sentences, codes and arguments travel through their construction path.
use exact_game_core::data::refusal::Argument;
use exact_game_core::{Player, Tick};
use exact_game_input::{AxisConfig, Bindings, ConnectionId, Device, Hub, HubError, RefusalFault};

fn lifecycle(case: u8) -> HubError {
    let mut hub = Hub::new(Bindings::new());
    let device = Device::keyboard("keys");
    hub.join(ConnectionId(7), device.clone(), Some(Player(0)), Tick(10))
        .unwrap();
    match case {
        0 => hub
            .join(ConnectionId(7), device, Some(Player(0)), Tick(10))
            .unwrap_err(),
        1 => hub.leave(ConnectionId(8), Tick(10)).unwrap_err(),
        _ => hub.leave(ConnectionId(7), Tick(9)).unwrap_err(),
    }
}

macro_rules! case {
    ($name:ident, $error:expr, $sentence:literal, $code:literal, [$($arg:expr),*]) => {
        mod $name {
            use super::*;
            fn check(fault: Option<RefusalFault>) {
                let error = $error;
                assert_eq!(error.to_string(), $sentence);
                #[cfg(debug_assertions)]
                let fragment = match fault {
                    Some(fault) => error.into_fragment_seeded(fault),
                    None => error.into_fragment(),
                };
                #[cfg(not(debug_assertions))]
                let fragment = { let _ = fault; error.into_fragment() };
                assert_eq!(fragment.to_string(), $sentence);
                assert_eq!(fragment.data.code, $code);
                assert_eq!(fragment.data.arguments, vec![$($arg),*]);
            }
            #[test]
            fn sentence_code_and_arguments() { check(None); }
            #[cfg(debug_assertions)]
            #[test]
            fn seeded_sentence_is_refused() {
                assert!(std::panic::catch_unwind(|| check(Some(RefusalFault::Sentence))).is_err());
            }
            #[cfg(debug_assertions)]
            #[test]
            fn seeded_missing_arguments_are_refused() {
                assert!(std::panic::catch_unwind(|| check(Some(RefusalFault::Arguments))).is_err());
            }
        }
    };
}

case!(
    dead_zone,
    HubError::Bindings(AxisConfig::new(1.0, 1.0).unwrap_err()),
    "invalid axis: dead_zone 1; use a finite value in [0, 1)",
    "E0403",
    [Argument::Float(1.0f32.to_bits())]
);
case!(
    nan,
    HubError::Bindings(AxisConfig::new(f32::NAN, 1.0).unwrap_err()),
    "invalid axis: dead_zone NaN; use a finite value in [0, 1)",
    "E0403",
    [Argument::Float(f32::NAN.to_bits())]
);
case!(
    scale,
    HubError::Bindings(AxisConfig::new(0.0, 0.0).unwrap_err()),
    "invalid axis: scale 0; use a nonzero finite scale in [-1024, 1024]",
    "E0404",
    [Argument::Float(0)]
);
case!(overlap, HubError::Bindings(Bindings::parse("p0 action jump Space\np0 action fire Space").unwrap_err()),
    "ambiguous binding for p0: `Space` (`fire`) vs `Space` (`jump`); remove one overlapping binding", "E0405",
    [Argument::Unsigned(0), Argument::Owned("Space".into()), Argument::Owned("fire".into()), Argument::Owned("Space".into()), Argument::Owned("jump".into())]);
case!(
    composite,
    HubError::Bindings(Bindings::parse("p0 composite move KeyW KeyW KeyA KeyD").unwrap_err()),
    "ambiguous binding for p0: `KeyW` (`move`) vs `KeyW` (`move`); remove one overlapping binding",
    "E0405",
    [
        Argument::Unsigned(0),
        Argument::Owned("KeyW".into()),
        Argument::Owned("move".into()),
        Argument::Owned("KeyW".into()),
        Argument::Owned("move".into())
    ]
);
case!(target, HubError::Bindings(Bindings::new().bind_action(Player(0), "bad name", "Space").unwrap_err()),
    "invalid target `bad name`; use nonempty ASCII graphic characters except #, with no spaces or newlines", "E0406", [Argument::Owned("bad name".into())]);
case!(
    parse,
    HubError::Bindings(Bindings::parse("p0 action").unwrap_err()),
    "bindings line 1: too few tokens",
    "E0407",
    [
        Argument::Unsigned(1),
        Argument::Owned("too few tokens".into())
    ]
);
case!(
    duplicate,
    lifecycle(0),
    "connection 7 already joined; leave it before joining again",
    "E0410",
    [Argument::Unsigned(7)]
);
case!(
    absent,
    lifecycle(1),
    "connection 8 is not joined; join it first",
    "E0411",
    [Argument::Unsigned(8)]
);
case!(
    order,
    lifecycle(2),
    "hub tick 9 precedes 10; use a tick at or after 10",
    "E0412",
    [Argument::Unsigned(9), Argument::Unsigned(10)]
);
