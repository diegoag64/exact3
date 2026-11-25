//! How a number and a colour mix, once for the CPU and the shader: [`crate::Lerp`]
//! for `f32` and `u8` is this Rust, and [`TEXT`] the same as WGSL, where a colour
//! is one word of four channels, red in the low byte (as `unpack4x8unorm` reads it).

crate::shader_fns! {
    fn exact_lerp(a: f32, b: f32, t: f32) -> f32 {
        return a + (b - a) * t;
    }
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
