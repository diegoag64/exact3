//! How a number and a colour mix, once for the CPU and the shader: [`crate::Lerp`]
//! for `f32` and `u8` is this Rust, and [`TEXT`] the same as WGSL, where a colour
//! is one word of four channels, red in the low byte (as `unpack4x8unorm` reads it).
//!
//! A number mixes as `a + (b − a)·t`, and in halves when an end is past 1e38, where
//! the difference could overflow: halving is exact there, so it is the same to the
//! bit wherever the difference is finite. Its ends are `a` and `b` themselves, which
//! the rounding of a far end's difference would lose.
//!
//! The shader's poses mix by the same body under another name, [`pose`]'s, which the
//! shader prelude holds: a shader that also names the tracks' text, which holds
//! `exact_lerp`, defines each once.

/// The number mix's one body, named, followed by the definitions after it.
macro_rules! number_mix {
    ($name:ident; $($rest:tt)*) => {
        crate::shader_fns! {
            fn $name(a: f32, b: f32, t: f32) -> f32 {
                let low = (a <= -1.0e38f32) | (b <= -1.0e38f32);
                let far = low | (a >= 1.0e38f32) | (b >= 1.0e38f32);
                let s = select(1.0f32, 0.5f32, far);
                let mixed = (a * s + (b * s - a * s) * t) * select(1.0f32, 2.0f32, far);
                return select(select(mixed, b, t == 1.0f32), a, t == 0.0f32);
            }
            $($rest)*
        }
    };
}

/// The number mix as the shader prelude mixes a pose's translation and scale.
pub mod pose {
    number_mix! { exact_pose_mix; }
}

number_mix! {
    exact_lerp;
    fn exact_colour_weight(t: f32) -> u32 {
        return u32(min(max(t, 0.0f32), 1.0f32) * 256.0f32 + 0.5f32);
    }
    fn exact_colour_channel(a: u32, b: u32, w: u32) -> u32 {
        return (a * (256u32 - w) + b * w + 128u32) >> 8u32;
    }
    fn exact_colour(a: u32, b: u32, t: f32) -> u32 {
        let w = exact_colour_weight(t);
        let red = exact_colour_channel(a & 255u32, b & 255u32, w);
        let green = exact_colour_channel((a >> 8u32) & 255u32, (b >> 8u32) & 255u32, w);
        let blue = exact_colour_channel((a >> 16u32) & 255u32, (b >> 16u32) & 255u32, w);
        let alpha = exact_colour_channel(a >> 24u32, b >> 24u32, w);
        return red | (green << 8u32) | (blue << 16u32) | (alpha << 24u32);
    }
}
