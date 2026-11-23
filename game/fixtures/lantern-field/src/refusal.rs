//! Delivery refusals retain their code and arguments without formatting a sentence.
#![allow(unexpected_cfgs)]

#[rustfmt::skip]
#[cfg(any(exact_delivery_refusals, exact_lantern_delivery_refusals, all(target_arch = "wasm32", not(debug_assertions))))]
fn raise(code: &'static str, arguments: Vec<exact_game_core::data::refusal::Argument>) -> ! {
    exact_game_core::data::refusal::raise_refusal(exact_game_core::data::refusal::Refusal { code, arguments })
}

#[rustfmt::skip]
macro_rules! refusals {
    ($( $name:ident ($($arg:ident : $ty:ty),*) = $code:literal : $message:literal; )*) => {
        $( #[cfg_attr(debug_assertions, track_caller)] pub(crate) fn $name($($arg: $ty),*) -> ! {
            let _ = ($(&$arg),*);
            #[cfg(not(any(exact_delivery_refusals, exact_lantern_delivery_refusals, all(target_arch = "wasm32", not(debug_assertions)))))]
            panic!($message);
            #[cfg(any(exact_delivery_refusals, exact_lantern_delivery_refusals, all(target_arch = "wasm32", not(debug_assertions))))]
            raise($code, vec![$($arg.into()),*]);
        } )*
    };
}

// The web build reads this declaration to emit the same templates and argument names.
refusals! {
    moths_range() = "E0420": "moths must be in 200..=400; fix: choose a supported swarm size";
    field_scale_zero() = "E0421": "field_scale must be positive; fix: use 1 for the normal field";
}
