//! A resolve's refusals: each a sentence in development and a code with its
//! arguments in a delivery, whose sentences the page's sidecar holds.

use exact_game_core::data::refusal::Fragment;

macro_rules! refusals {
    ($( $name:ident ($($arg:ident : $ty:ty),*) = $code:literal : $message:literal; )*) => {
        $(pub(crate) fn $name($($arg: $ty),*) -> Fragment {
            #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
            { Fragment::new(format!($message), $code, vec![$($arg.into()),*]) }
            #[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
            { Fragment::delivery($code, vec![$($arg.into()),*]) }
        })*
    };
}

refusals! {
    format(found: u32, read: u32) = "E0700": "the scene bundle has format {found}, and this build reads format {read}; bake the content again with this build's tool";
    rate(bundle: u32, build: u32) = "E0701": "the scene bundle's durations were baked at {bundle} ticks a second, and this build runs at {build}; bake the content again at the build's rate";
    unknown(id: u64) = "E0702": "the scene bundle carries the schema of {id:#018x}, and this build has no saved column, parameter record or row type of that id; register it, or bake the content again with this build's tool";
    evolve(id: u64, why: &'static str) = "E0703": "the scene bundle's schema of {id:#018x} does not evolve to this build's: {why}; keep the field, give an added field `#[data(default)]`, or bake the content again";
    params(part: u64, record: u64) = "E0704": "prefab {part:#018x} of the scene bundle takes the parameter record {record:#018x}, which this build does not list; list it in the game's `authoring::Authored`, or bake the content again";
    row(part: u64, node: u32, column: u64, why: &'static str) = "E0705": "node {node} of part {part:#018x} in the scene bundle has a row of column {column:#018x} this build's reader refuses: {why}; change the value in the scene, or bake the content again";
    hole(part: u64, node: u32, column: u64, why: &'static str) = "E0706": "a hole of column {column:#018x} at node {node} of part {part:#018x} in the scene bundle {why}; bake the content again with this build's tool";
    capacity(part: u64, column: u64, tag: u32) = "E0707": "parameter field {tag} of prefab {part:#018x} in the scene bundle can hold more than the place in column {column:#018x} it fills; give the field a capacity no larger, or the component one no smaller";
    table(row: u64, key: u64, why: &'static str) = "E0708": "the row {key:#018x} of the table of {row:#018x} in the scene bundle is refused by this build's reader: {why}; change the row, or bake the content again";
    malformed(what: &'static str) = "E0709": "the scene bundle is not one a bake writes: {what}; bake the content again";
}
