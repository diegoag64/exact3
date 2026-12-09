// Single-source WGSL implementation of `ShadowQuality::High` UV-space RPDB,
// 12-tap IGN-rotated Vogel-disk PCF, and 10% cascade cross-fade + outer fadeout
// (`LLP 1232.000 D5`, `P11`).
//
// Callers provide:
// - `lit_compared(i: u32, uv: vec2f, z: f32) -> f32`
// - `lit_sun_matrix(i: u32) -> mat4x4f`
// - `lit_sun_count() -> u32`
// - `lit_sun_size() -> f32`

const LIT_VOGEL_GOLDEN_ANGLE: f32 = 2.39996323;

fn lit_ign(frag_xy: vec2f) -> f32 {
    return fract(52.9829189 * fract(dot(floor(frag_xy), vec2f(0.06711056, 0.00583715))));
}

fn lit_rpdb_dz_duv(m: mat4x4f, dw_dx: vec3f, dw_dy: vec3f) -> vec2f {
    let dc_dx = (m * vec4f(dw_dx, 0.0)).xyz;
    let dc_dy = (m * vec4f(dw_dy, 0.0)).xyz;
    let duv_dx = vec2f(dc_dx.x * 0.5, -dc_dx.y * 0.5);
    let duv_dy = vec2f(dc_dy.x * 0.5, -dc_dy.y * 0.5);
    let det = duv_dx.x * duv_dy.y - duv_dy.x * duv_dx.y;
    if (abs(det) <= 1e-10) {
        return vec2f(0.0);
    }
    return vec2f(
        duv_dy.y * dc_dx.z - duv_dx.y * dc_dy.z,
        -duv_dy.x * dc_dx.z + duv_dx.x * dc_dy.z,
    ) / det;
}

fn lit_vogel_pcf_12(
    i: u32,
    uv: vec2f,
    clip_z: f32,
    dz_duv: vec2f,
    max_bias: f32,
    size: f32,
    radius_texels: f32,
    angle: f32,
) -> f32 {
    var sum = 0.0;
    let inv_size = 1.0 / size;
    for (var k = 0u; k < 12u; k++) {
        let r = sqrt((f32(k) + 0.5) / 12.0) * radius_texels;
        let theta = f32(k) * LIT_VOGEL_GOLDEN_ANGLE + angle;
        let off_uv = vec2f(cos(theta), sin(theta)) * (r * inv_size);
        let z_bias = clamp(dot(off_uv, dz_duv), -max_bias, max_bias);
        let z_tap = clamp(clip_z + z_bias, 0.0, 1.0);
        sum += lit_compared(i, uv + off_uv, z_tap);
    }
    return sum * (1.0 / 12.0);
}

fn lit_sunlit_high(
    world: vec3f,
    n: vec3f,
    toward: vec3f,
    dw_dx: vec3f,
    dw_dy: vec3f,
    frag_xy: vec2f,
    jitter_phase: f32,
    radius_texels: f32,
    blend_frac: f32,
) -> f32 {
    let size = lit_sun_size();
    let cascades = lit_sun_count();
    let cosine = clamp(dot(n, toward), 0.0, 1.0);
    let lean = 0.75 + 0.5 * sqrt(max(1.0 - cosine * cosine, 0.0));
    let margin = (radius_texels + 1.5) / size;
    let base_ign = lit_ign(frag_xy);
    let temporal = select(0.0, fract(jitter_phase * 0.61803399), jitter_phase != 0.0);
    let angle = (base_ign + temporal) * 6.2831853;
    let blend_uv = 0.5 * blend_frac;

    for (var i = 0u; i < cascades; i++) {
        let m = lit_sun_matrix(i);
        let texel = 2.0 / (length(vec3f(m[0].x, m[1].x, m[2].x)) * size);
        let clip = m * vec4f(world + n * (texel * lean), 1.0);
        let uv = clip.xy * vec2f(0.5, -0.5) + 0.5;
        let inside = all(uv >= vec2f(margin)) && all(uv <= vec2f(1.0 - margin));
        if (inside && clip.z >= 0.0 && clip.z <= 1.0) {
            let dz_duv = lit_rpdb_dz_duv(m, dw_dx, dw_dy);
            let texel_depth_span = length(vec3f(m[0].z, m[1].z, m[2].z)) * texel;
            let max_bias = 4.0 * texel_depth_span;
            let vis = lit_vogel_pcf_12(i, uv, clip.z, dz_duv, max_bias, size, radius_texels, angle);

            let edge = max(abs(uv.x - 0.5), abs(uv.y - 0.5));
            let band_end = 0.5 - margin;
            let band_start = band_end - blend_uv;
            if (blend_uv > 1e-5 && edge > band_start) {
                let raw_t = clamp((edge - band_start) / blend_uv, 0.0, 1.0);
                let t = raw_t * raw_t * (3.0 - 2.0 * raw_t);
                if (i + 1u < cascades) {
                    let m_next = lit_sun_matrix(i + 1u);
                    let texel_n = 2.0 / (length(vec3f(m_next[0].x, m_next[1].x, m_next[2].x)) * size);
                    let clip_n = m_next * vec4f(world + n * (texel_n * lean), 1.0);
                    let uv_n = clip_n.xy * vec2f(0.5, -0.5) + 0.5;
                    let inside_n = all(uv_n >= vec2f(margin)) && all(uv_n <= vec2f(1.0 - margin));
                    if (inside_n && clip_n.z >= 0.0 && clip_n.z <= 1.0) {
                        let dz_n = lit_rpdb_dz_duv(m_next, dw_dx, dw_dy);
                        let span_n = length(vec3f(m_next[0].z, m_next[1].z, m_next[2].z)) * texel_n;
                        let vis_n = lit_vogel_pcf_12(
                            i + 1u,
                            uv_n,
                            clip_n.z,
                            dz_n,
                            4.0 * span_n,
                            size,
                            radius_texels,
                            angle,
                        );
                        return mix(vis, vis_n, t);
                    }
                } else {
                    return mix(vis, 1.0, t);
                }
            }
            return vis;
        }
    }
    return 1.0;
}
