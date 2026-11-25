//! Typed refusals retain their code and plain arguments without formatting a sentence in delivery.
#![allow(unexpected_cfgs)]

use crate::Character;
use exact_game_core::data::refusal::Fragment;
#[cfg(any(
    exact_delivery_refusals,
    exact_kinematic_delivery_refusals,
    all(target_arch = "wasm32", not(debug_assertions))
))]
use exact_game_core::data::refusal::{raise_refusal, Argument, Refusal};
use exact_game_core::Entity;

#[cfg(any(
    exact_delivery_refusals,
    exact_kinematic_delivery_refusals,
    all(target_arch = "wasm32", not(debug_assertions))
))]
fn raise(code: &'static str, arguments: Vec<Argument>) -> ! {
    #[cfg(exact_kinematic_seed_refusal)]
    let arguments = {
        let mut b = arguments;
        b.clear();
        b
    };
    raise_refusal(Refusal { code, arguments })
}

#[rustfmt::skip]
macro_rules! fragments {
    ($( $name:ident ($($arg:ident : $ty:ty),*) = $code:literal : $message:literal; )*) => {
        $( fn $name($($arg: $ty),*) -> Fragment {
            let _ = ($(&$arg),*);
            #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
            { Fragment::new(format!($message), $code, vec![$($arg.into()),*]) }
            #[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
            { Fragment::delivery($code, vec![$($arg.into()),*]) }
        } )*
    };
}

#[rustfmt::skip]
macro_rules! refusals {
    ($( $name:ident ($($arg:ident : $ty:ty),*) = $code:literal : $message:literal; )*) => {
        $( #[cfg_attr(debug_assertions, track_caller)] #[allow(clippy::too_many_arguments)] pub(crate) fn $name($($arg: $ty),*) -> ! {
            let _ = ($(&$arg),*);
            #[cfg(not(any(exact_delivery_refusals, exact_kinematic_delivery_refusals, all(target_arch = "wasm32", not(debug_assertions)))))]
            panic!($message);
            #[cfg(any(exact_delivery_refusals, exact_kinematic_delivery_refusals, all(target_arch = "wasm32", not(debug_assertions))))]
            raise($code, vec![$($arg.into()),*]);
        } )*
    };
}

// The web build reads these declarations to emit the same templates and argument names.
fragments! {
    plane_none() = "E0326": "None";
    plane_some(x: f32, y: f32, z: f32) = "E0327": "Some(Vec3 {{ x: {x:?}, y: {y:?}, z: {z:?} }})";
}

refusals! {
    character_invalid_inner(index: u32, gen: u32, radius: f32, height: f32, slope: f32, step: f32, snap: f32, skin: f32, touches: u32, plane: Fragment) = "E0320": "the character {index}v{gen} is Character {{ radius: {radius:?}, height: {height:?}, slope: {slope:?}, step: {step:?}, snap: {snap:?}, skin: {skin:?}, touches: {touches}, plane: {plane} }}; give it a radius above zero, a height of at least twice its radius, a slope from zero to below a right angle, a step and a snap of at least zero, a skin above zero and below its radius, and a plane, if any, of a finite normal that is not zero";
    missing_character(index: u32, gen: u32) = "E0321": "{index}v{gen} has no Character; give it one before walking it";
    non_finite_motion(index: u32, gen: u32, x: f32, y: f32, z: f32) = "E0322": "the motion of the character {index}v{gen} is Vec3 {{ x: {x:?}, y: {y:?}, z: {z:?} }}; give it finite coordinates";
    character_has_parent(index: u32, gen: u32) = "E0323": "the character {index}v{gen} has a parent; a character is a root of the hierarchy, so its transform is where it is in the world";
    missing_transform(index: u32, gen: u32) = "E0324": "the character {index}v{gen} has no Transform; give it one";
    pairs_limit(n: usize, most: usize) = "E0325": "the trigger pairs would number {n}, past the {most} the crate was registered with; raise `Limits::PAIRS` in the type the game registers exact-game-physics-kinematic with (each pair is a key in the nodes of 16 to 32 of the saved pairs, and again in those of their index by higher entity), or give sensors fewer layers to touch";
}

#[track_caller]
pub(crate) fn character_invalid(e: Entity, c: Character) -> ! {
    let plane = match c.plane {
        None => plane_none(),
        Some(n) => plane_some(n.x, n.y, n.z),
    };
    character_invalid_inner(
        e.index,
        e.generation,
        c.radius,
        c.height,
        c.slope,
        c.step,
        c.snap,
        c.skin,
        c.touches,
        plane,
    )
}
