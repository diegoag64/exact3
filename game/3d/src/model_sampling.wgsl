// Four addressed texel centres preserve bilinear seams on either axis.
fn model_level(t: texture_2d_array<f32>, uv: vec2f, address: u32, layer: i32, level: f32) -> vec4f {
    let size = f32(textureDimensions(t, i32(level)).x);
    let pixel = uv * size - 0.5;
    let base = floor(pixel) + 0.5;
    let f = fract(pixel);
    let a = textureSampleLevel(t, model_clamp, model_uv(base / size, address, size), layer, level);
    let b = textureSampleLevel(t, model_clamp, model_uv((base + vec2f(1.0, 0.0)) / size, address, size), layer, level);
    let c = textureSampleLevel(t, model_clamp, model_uv((base + vec2f(0.0, 1.0)) / size, address, size), layer, level);
    let d = textureSampleLevel(t, model_clamp, model_uv((base + 1.0) / size, address, size), layer, level);
    return mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
}

fn model_sample(t: texture_2d_array<f32>, uv: vec2f, address: u32, layer: i32, dx: vec2f, dy: vec2f) -> vec4f {
    if (address == 0u) { return textureSampleGrad(t, model_clamp, uv, layer, dx, dy); }
    if (address == 5u) { return textureSampleGrad(t, model_repeat, uv, layer, dx, dy); }
    let size = f32(textureDimensions(t).x);
    let footprint = max(dot(dx * size, dx * size), dot(dy * size, dy * size));
    let top = f32(textureNumLevels(t) - 1u);
    let lod = clamp(0.5 * log2(max(footprint, 1.0)), 0.0, top);
    let low = floor(lod);
    return mix(model_level(t, uv, address, layer, low), model_level(t, uv, address, layer, min(low + 1.0, top)), fract(lod));
}
