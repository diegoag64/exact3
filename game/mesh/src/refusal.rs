//! Registration limits travel as data without constructing a delivery sentence.
use exact_game_core::data::refusal::{raise_refusal, Refusal};

// The declaration supplies the host's template and ordered argument names.
macro_rules! refusals {
    ($name:ident ($($arg:ident : $ty:ty),*) = $code:literal : $message:literal;) => {
        pub(crate) fn $name($($arg: $ty),*) -> ! {
            raise_refusal(Refusal { code: $code, arguments: vec![$($arg.into()),*] })
        }
    };
}
refusals! {
    model_limit(count: usize, most: usize) = "E1200": "meshes already holds {count} models, its limit of {most}: share a model across instances or use a second producer";
}
