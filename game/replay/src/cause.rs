//! A refusal from beneath the replay, nested in the replay's own: the core's and the
//! codec's carry the code and arguments of their row in the session's table, which holds
//! their sentences (`game/session/src/refusal.rs`); the standard library's, rows of the
//! replay's. A development build keeps each one's sentence beside it.
use exact_game_core::{data::DecodeError, LinkRule, LoadError, Refused, SimError};
use exact_game_data::refusal::{Argument, Fragment};

/// The save format the core reads, which a refused version names.
const SAVE_VERSION: u32 = 5;

fn nested(
    code: &'static str,
    arguments: Vec<Argument>,
    _text: impl FnOnce() -> String,
) -> Fragment {
    #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
    {
        Fragment::new(_text(), code, arguments)
    }
    #[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
    {
        Fragment::delivery(code, arguments)
    }
}

/// What a nested fragment carries, as an argument of another.
fn inner(fragment: Fragment) -> Argument {
    fragment.into()
}

pub(crate) fn decode(e: DecodeError) -> Fragment {
    let (code, arguments): (_, Vec<Argument>) = match &e {
        DecodeError::End { at } => ("E0120", vec![(*at).into()]),
        DecodeError::Invalid { at, what } => ("E0121", vec![(*at).into(), (*what).into()]),
        DecodeError::UnknownField { ty, tag } => ("E0122", vec![(*ty).into(), (*tag).into()]),
        DecodeError::MissingField { ty, tag } => ("E0123", vec![(*ty).into(), (*tag).into()]),
        DecodeError::UnknownVariant { ty, tag } => ("E0124", vec![(*ty).into(), (*tag).into()]),
        DecodeError::TooLong { capacity, len } => {
            ("E0125", vec![(*capacity).into(), (*len).into()])
        }
        DecodeError::Reshaped { ty } => ("E0126", vec![(*ty).into()]),
    };
    nested(code, arguments, || e.to_string())
}

pub(crate) fn sim(e: SimError) -> Fragment {
    let (code, arguments): (_, Vec<Argument>) = match &e {
        SimError::InitialContent(f) => return f.clone(),
        SimError::DuplicateId { name, other } => ("E0130", vec![(*name).into(), (*other).into()]),
        SimError::DuplicateList { name } => ("E0131", vec![(*name).into()]),
        SimError::DerivedReadsNothing { name } => ("E0132", vec![(*name).into()]),
        SimError::DerivedReadsUnknown { name, id } => ("E0133", vec![(*name).into(), (*id).into()]),
        SimError::Shape { what } => ("E0134", vec![(*what).into()]),
        SimError::Pause { field, why } => ("E0135", vec![(*field).into(), (*why).into()]),
        SimError::DuplicateCapability {
            name,
            first,
            second,
        } => (
            "E0136",
            vec![(*name).into(), (*first).into(), (*second).into()],
        ),
        SimError::Content { id, why } => ("E0137", vec![(*id).into(), (*why).into()]),
    };
    nested(code, arguments, || e.to_string())
}

fn link(rule: &LinkRule) -> Fragment {
    let (code, arguments): (_, Vec<Argument>) = match rule {
        LinkRule::Dead(e) => ("E0140", vec![e.index.into(), e.generation.into()]),
        LinkRule::NotReciprocal => ("E0141", vec![]),
        LinkRule::NotAnEnd => ("E0142", vec![]),
        LinkRule::NotInItsParentsList => ("E0143", vec![]),
        LinkRule::Cycle => ("E0144", vec![]),
        _ => ("E0145", vec![]),
    };
    nested(code, arguments, || rule.to_string())
}

pub(crate) fn load(e: LoadError) -> Fragment {
    let (code, arguments): (_, Vec<Argument>) = match &e {
        LoadError::Content(f) => return f.clone(),
        LoadError::Registration(e) => return sim(e.clone()),
        LoadError::Decode(e) => return decode(e.clone()),
        LoadError::NotASave => ("E0150", vec![]),
        LoadError::Version { saved } => ("E0151", vec![(*saved).into(), SAVE_VERSION.into()]),
        LoadError::Chance { saved, current } => ("E0152", vec![(*saved).into(), (*current).into()]),
        LoadError::UnknownComponent { id } => ("E0153", vec![(*id).into()]),
        LoadError::UnknownResource { id } => ("E0154", vec![(*id).into()]),
        LoadError::DuplicateResource { id } => ("E0167", vec![(*id).into()]),
        LoadError::ContentSection { id } => ("E0168", vec![(*id).into()]),
        LoadError::UnknownCapability { name } => ("E0155", vec![name.clone().into()]),
        LoadError::DuplicateCapability { name } => ("E0176", vec![name.clone().into()]),
        LoadError::UnknownStorage { id, storage } => {
            ("E0156", vec![(*id).into(), (*storage).into()])
        }
        LoadError::ResourceClass {
            id,
            name,
            saved_content,
        } => {
            let code = if *saved_content { "E0169" } else { "E0170" };
            (code, vec![(*id).into(), (*name).into()])
        }
        LoadError::Mismatch {
            what,
            saved,
            current,
        } => (
            "E0157",
            vec![(*what).into(), (*saved).into(), (*current).into()],
        ),
        LoadError::ContentMismatch {
            id,
            name,
            saved,
            current,
        } => {
            let arguments = vec![
                (*id).into(),
                (*name).into(),
                (*saved).into(),
                (*current).into(),
            ];
            ("E0159", arguments)
        }
        LoadError::Links { entity, rule } => {
            let at = vec![
                entity.index.into(),
                entity.generation.into(),
                inner(link(rule)),
            ];
            ("E0158", at)
        }
    };
    nested(code, arguments, || e.to_string())
}

pub(crate) fn refused(e: Refused) -> Fragment {
    let (code, arguments): (_, Vec<Argument>) = match &e {
        Refused::Content(f) => return f.clone(),
        Refused::PressLimit { player, action } => {
            ("E0160", vec![player.0.into(), action.clone().into()])
        }
        Refused::InputBeforeNow { at, now } => ("E0161", vec![at.0.into(), now.0.into()]),
        Refused::RestoreConfirmed {
            checkpoint,
            confirmed,
        } => ("E0162", vec![checkpoint.0.into(), confirmed.0.into()]),
        Refused::RestoreOtherHistory => ("E0163", vec![]),
        Refused::RestoreOtherRecording => ("E0175", vec![]),
        Refused::ConfirmAhead { through, now } => ("E0164", vec![through.0.into(), now.0.into()]),
        Refused::DeliveryOtherHistory => ("E0165", vec![]),
        Refused::Arguments(d) => ("E0166", vec![inner(decode(d.clone()))]),
    };
    nested(code, arguments, || e.to_string())
}

/// The standard library's refusal of an integer, as a row of its kind.
pub(crate) fn int(e: std::num::ParseIntError) -> Fragment {
    use crate::refusal::*;
    use std::num::IntErrorKind;
    match e.kind() {
        IntErrorKind::Empty => int_empty(),
        IntErrorKind::InvalidDigit => int_digit(),
        IntErrorKind::PosOverflow => int_over(),
        IntErrorKind::NegOverflow => int_under(),
        IntErrorKind::Zero => int_zero(),
        _ => int_other(),
    }
    .0
}

/// The standard library's refusal of UTF-8, as its own sentence.
pub(crate) fn utf8(e: std::str::Utf8Error) -> Fragment {
    match e.error_len() {
        Some(len) => crate::refusal::utf8_invalid(len, e.valid_up_to()).0,
        None => crate::refusal::utf8_incomplete(e.valid_up_to()).0,
    }
}

/// The core's refusal of a call, as the replay's.
pub(crate) fn call(e: Refused) -> crate::Error {
    crate::refusal::refused(refused(e))
}
