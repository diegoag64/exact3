//! Delivery refusals retain their code and arguments without formatting a sentence.
#![allow(unexpected_cfgs)]

pub use exact_game_core::data::refusal::{Argument, Refusal};

#[cfg(any(
    exact_delivery_refusals,
    exact_2d_delivery_refusals,
    all(target_arch = "wasm32", not(debug_assertions))
))]
fn raise(code: &'static str, arguments: Vec<Argument>) -> ! {
    #[cfg(exact_2d_seed_refusal)]
    let arguments = {
        let mut broken = arguments;
        broken.clear();
        broken
    };
    exact_game_core::data::refusal::raise_refusal(Refusal { code, arguments })
}

macro_rules! refusals {
    ($( $name:ident ($($arg:ident : $ty:ty),*) = $code:literal : $message:literal; )*) => {
        $( pub(crate) fn $name($($arg: $ty),*) -> ! {
            let _ = ($(&$arg),*);
            #[cfg(not(any(exact_delivery_refusals, exact_2d_delivery_refusals, all(target_arch = "wasm32", not(debug_assertions)))))]
            panic!($message);
            #[cfg(any(exact_delivery_refusals, exact_2d_delivery_refusals, all(target_arch = "wasm32", not(debug_assertions))))]
            raise($code, vec![$($arg.into()),*]);
        } )*
    };
}

// The web build reads this declaration to emit the same templates and argument names.
refusals! {
    atlas_size(w: u32, h: u32, expected: usize, actual: usize) = "E0200": "an atlas of {w} by {h} pixels is {expected} bytes, and {actual} were given: pass four bytes a pixel";
    atlas_grid(gw: u32, gh: u32, w: u32, h: u32) = "E0201": "a grid of {gw} by {gh} cells does not divide an atlas of {w} by {h} pixels: make each cell a whole number of pixels";
    cell(c: u16, cells: u32) = "E0202": "a sprite shows cell {c} of an atlas of {cells} cells: name a cell the atlas has";
    region(x: u32, y: u32, width: u32, height: u32, aw: u32, ah: u32) = "E0203": "a sprite pixel region ({x}, {y}, {width}x{height}) is empty or outside the {aw}x{ah} atlas: give a non-empty rectangle inside the atlas";
    alpha(name: &'static str) = "E0204": "{name} has alpha below 255 with Blend::Opaque: choose Blend::Alpha";
    circle(r: f32) = "E0205": "Shape::Circle radius ({r}) must be positive";
    ring(r: f32, w: f32) = "E0206": "Shape::Ring radius and width must be positive";
    arc(r: f32, w: f32, from: f32, to: f32) = "E0207": "Shape::Arc requires positive radius and width and finite angles";
    box_corner(x: f32, y: f32, c: f32) = "E0208": "Shape::Box corner exceeds its half extent or is invalid: use a corner within the smaller positive half extent";
    line(x: f32, y: f32, w: f32) = "E0209": "Shape::Line requires finite `to` and positive `width`";
    capsule(x: f32, y: f32, r: f32) = "E0210": "Shape::Capsule requires finite `to` and positive `radius`";
    outline(width: f32) = "E0211": "outline width must be >= 0";
    number(size: f32) = "E0212": "Number size ({size}) must be positive";
    order_y(y: f32) = "E0213": "Order::Y received non-finite y ({y}): keep world positions finite";
}

#[cfg(all(test, exact_2d_delivery_refusals))]
#[path = "../tests/unit/refusal.rs"]
mod tests;
