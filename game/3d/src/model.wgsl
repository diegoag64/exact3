// A model's shared material, optionally overridden for one instance.
fn model_material(in: LitOut) -> array<vec4f, 8> {
    var m = lit_payloads[in.material].v;
    if (in.over != 0u) {
        let o = lit_payloads[in.over].v;
        if (m[2].w == o[2].w) {
            let flags = u32(o[3].x);
            if ((flags & 1u) != 0u) { m[0] = o[0]; }
            if ((flags & 2u) != 0u) { m[1] = vec4f(o[1].rgb, m[1].w); }
            if ((flags & 12u) != 0u) {
                m[1].w = select(m[1].w, o[1].w, (flags & 4u) != 0u);
                m[2].x = select(m[2].x, o[2].x, (flags & 8u) != 0u);
            }
        }
    }
    return m;
}

fn model_axis(v: f32, wrap: u32, size: f32) -> f32 {
    if (wrap == 1u) { return fract(v); }
    let folded = select(v, 1.0 - abs(fract(v * 0.5) * 2.0 - 1.0), wrap == 2u);
    return clamp(folded, 0.5 / size, 1.0 - 0.5 / size);
}

fn model_uv(uv: vec2f, address: u32, size: f32) -> vec2f {
    return vec2f(model_axis(uv.x, address & 3u, size), model_axis(uv.y, address >> 2u, size));
}
