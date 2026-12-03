fn ao_det(a: vec3f, b: vec3f, c: vec3f) -> f32 {
    return dot(a, cross(b, c));
}

fn ao_cross4(a: vec4f, b: vec4f, c: vec4f) -> vec4f {
    return vec4f(
        ao_det(a.yzw, b.yzw, c.yzw),
        -ao_det(a.xzw, b.xzw, c.xzw),
        ao_det(a.xyw, b.xyw, c.xyw),
        -ao_det(a.xyz, b.xyz, c.xyz),
    );
}

fn ao_world(m: mat4x4f, uv: vec2f, z: f32) -> vec3f {
    let ndc = vec2f(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let p = ao_cross4(m[0] - ndc.x * m[3], m[1] - ndc.y * m[3], m[2] - z * m[3]);
    let q = select(p, -p, dot(m[3], p) < 0.0);
    return q.xyz / max(abs(q.w), 1e-6) * select(1.0, -1.0, q.w < 0.0);
}

fn effect(colour: vec4f, depth: vec4f, size: vec2f, point: vec2f, p: array<vec4f, 8>) -> vec4f {
    let intensity = clamp(p[0].x, 0.0, 2.0);
    let radius = max(p[1].x, 0.02);
    let bias = clamp(p[2].x, 0.0, 0.5);
    let taps = clamp(i32(p[3].x), 4, 16);
    if (intensity <= 0.001 || depth.x <= 1e-5) {
        return colour;
    }
    let m = transpose(exact_globals.view_proj);
    let limit = vec2i(size) - vec2i(1);
    let px = clamp(vec2i(point * size), vec2i(0), limit);
    let inv_size = vec2f(1.0) / max(size, vec2f(1.0));
    let pos = ao_world(m, point, depth.x);

    let px_l = clamp(px - vec2i(1, 0), vec2i(0), limit);
    let px_r = clamp(px + vec2i(1, 0), vec2i(0), limit);
    let px_u = clamp(px - vec2i(0, 1), vec2i(0), limit);
    let px_d = clamp(px + vec2i(0, 1), vec2i(0), limit);
    let dl = textureLoad(post_depth, px_l, 0);
    let dr = textureLoad(post_depth, px_r, 0);
    let du = textureLoad(post_depth, px_u, 0);
    let dd = textureLoad(post_depth, px_d, 0);

    let pl = ao_world(m, (vec2f(px_l) + 0.5) * inv_size, dl);
    let pr = ao_world(m, (vec2f(px_r) + 0.5) * inv_size, dr);
    let pu = ao_world(m, (vec2f(px_u) + 0.5) * inv_size, du);
    let pd = ao_world(m, (vec2f(px_d) + 0.5) * inv_size, dd);

    let dx = select(pos - pl, pr - pos, abs(dr - depth.x) < abs(dl - depth.x));
    let dy = select(pos - pu, pd - pos, abs(dd - depth.x) < abs(du - depth.x));
    let raw_n = cross(dy, dx);
    if (dot(raw_n, raw_n) < 1e-12) {
        return colour;
    }
    let normal = normalize(raw_n);

    // Estimate screen-space radius from world-space pixel step.
    let meters_per_px = max(min(length(dx), length(dy)), 1e-4);
    let screen_r = clamp(radius / meters_per_px, 2.0, min(size.x, size.y) * 0.08);
    let base_angle = fract(52.9829189 * fract(dot(vec2f(px), vec2f(0.06711056, 0.00583715)))) * 6.2831853;

    var occ = 0.0;
    for (var i = 0; i < taps; i++) {
        let fi = (f32(i) + 0.5) / f32(taps);
        let angle = base_angle + f32(i) * 2.3999632;
        let r = screen_r * sqrt(fi);
        let offset = vec2i(round(vec2f(cos(angle), sin(angle)) * r));
        let spx = clamp(px + offset, vec2i(0), limit);
        let sd = textureLoad(post_depth, spx, 0);
        if (sd <= 1e-5) {
            continue;
        }
        let sp = ao_world(m, (vec2f(spx) + 0.5) * inv_size, sd);
        let diff = sp - pos;
        let dist2 = dot(diff, diff);
        let dist = sqrt(max(dist2, 1e-8));
        if (dist > radius * 1.5 || dist < 1e-4) {
            continue;
        }
        let dir = diff / dist;
        let nd = max(dot(normal, dir) - bias, 0.0);
        let range = smoothstep(radius * 1.5, radius * 0.2, dist);
        occ += nd * range;
    }
    let ao = clamp(1.0 - (occ / f32(taps)) * intensity * 2.2, 0.12, 1.0);
    return vec4f(colour.rgb * ao, colour.a);
}
