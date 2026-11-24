//! Typed refusals retain their code and plain arguments without formatting a sentence in delivery.
#![allow(unexpected_cfgs)]

#[cfg(any(
    exact_delivery_refusals,
    exact_input_delivery_refusals,
    all(target_arch = "wasm32", not(debug_assertions))
))]
use exact_game_core::data::refusal::{raise_refusal, Argument, Refusal};

#[cfg(any(
    exact_delivery_refusals,
    exact_input_delivery_refusals,
    all(target_arch = "wasm32", not(debug_assertions))
))]
fn raise(code: &'static str, arguments: Vec<Argument>) -> ! {
    #[cfg(exact_input_seed_refusal)]
    let arguments = {
        let mut b = arguments;
        b.clear();
        b
    };
    raise_refusal(Refusal { code, arguments })
}

#[rustfmt::skip]
macro_rules! refusals {
    ($( $name:ident ($($arg:ident : $ty:ty),*) = $code:literal : $message:literal; )*) => {
        $( #[allow(dead_code)] #[cfg_attr(debug_assertions, track_caller)] pub(crate) fn $name($($arg: $ty),*) -> ! {
            let _ = ($(&$arg),*);
            #[cfg(not(any(exact_delivery_refusals, exact_input_delivery_refusals, all(target_arch = "wasm32", not(debug_assertions)))))]
            panic!($message);
            #[cfg(any(exact_delivery_refusals, exact_input_delivery_refusals, all(target_arch = "wasm32", not(debug_assertions))))]
            raise($code, vec![$($arg.into()),*]);
        } )*
    };
}

// The web build reads this declaration to emit the same templates and argument names.
refusals! {
    raw_out_of_order(at: u64, last: u64) = "E0400": "raw: hub tick {at} precedes {last}; use a tick at or after {last}";
    lost_out_of_order(at: u64, last: u64) = "E0401": "lost: hub tick {at} precedes {last}; use a tick at or after {last}";
    unknown_control(name: String) = "E0402": "unknown physical control `{name}`; use a listed control name";
}
