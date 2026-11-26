// What a cascade says of a point of depth `z` at `uv`: the mean of four
// comparisons half a texel either side, each filtered bilinearly by the
// comparison sampler, of whether the point is as near the sun as the texels or
// nearer (reversed depth: greater or equal).
fn lit_filtered(i: u32, uv: vec2f, z: f32, size: f32) -> f32 {
    let d = 0.5 / size;
    let low = lit_compared(i, uv + vec2f(-d, -d), z) + lit_compared(i, uv + vec2f(d, -d), z);
    let high = lit_compared(i, uv + vec2f(-d, d), z) + lit_compared(i, uv + vec2f(d, d), z);
    return 0.25 * (low + high);
}

// How much of the sun's light reaches a point of a surface whose normal is `n`:
// what the finest cascade that holds it says; all of it past the last cascade.
// The point first moves out along its normal by a texel and a half of the
// cascade, more as the surface turns from the sun, so a lit surface does not
// shadow itself.
fn lit_sunlit(world: vec3f, n: vec3f) -> f32 {
    let toward = lit_payloads[LIT_LIGHTS].v[0].xyz;
    let size = f32(textureDimensions(lit_sun0).x);
    let cosine = clamp(dot(n, toward), 0.0, 1.0);
    let lean = 1.5 + sqrt(1.0 - cosine * cosine);
    for (var i = 0u; i < LIT_CASCADES; i++) {
        let m = exact_globals.reads[i];
        let texel = 2.0 / (length(vec3f(m[0].x, m[1].x, m[2].x)) * size);
        let clip = m * vec4f(world + n * texel * lean, 1.0);
        let uv = clip.xy * vec2f(0.5, -0.5) + 0.5;
        let margin = 2.0 / size;
        let inside = all(uv >= vec2f(margin)) && all(uv <= vec2f(1.0 - margin));
        if (inside && clip.z >= 0.0 && clip.z <= 1.0) {
            return lit_filtered(i, uv, clip.z, size);
        }
    }
    return 1.0;
}

// The sun's share at a fragment: all of it for a material that does not
// receive shadows.
fn lit_shadow(in: LitOut, front: bool) -> f32 {
    if (lit_payloads[in.material].v[2].z != 0.0) {
        return 1.0;
    }
    return lit_sunlit(in.world, lit_normal(in, front));
}

@fragment
fn lit_opaque_sun(in: LitOut, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    return lit_shade(in, front, lit_shadow(in, front));
}

@fragment
fn lit_cutout_sun(in: LitOut, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    if (!lit_kept(in)) {
        discard;
    }
    return lit_shade(in, front, lit_shadow(in, front));
}
