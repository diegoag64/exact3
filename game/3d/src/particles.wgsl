// 3D GPU-evaluated billboards: zero per-frame CPU particle stepping.
// Supports local & world space, bursts & continuous loops, alpha & additive
// linear HDR blending, velocity-aligned streaks, gravity, drag, wind, and
// smooth turbulence.

struct P3dPayload {
    v: array<vec4f, 10>,
}
@group(1) @binding(0) var<storage, read> p3d_payloads: array<P3dPayload>;

struct P3dOut {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
    @location(1) colour: vec4f,
    @location(2) @interpolate(flat) shape: u32,
}

fn p3d_hash(x_in: u32) -> u32 {
    var x = x_in;
    x ^= x >> 16u;
    x *= 0x7feb352du;
    x ^= x >> 15u;
    x *= 0x846ca68bu;
    x ^= x >> 16u;
    return x;
}

fn p3d_rand(seed: u32, idx: u32, channel: u32) -> f32 {
    let h = p3d_hash(seed ^ (idx * 747796405u + channel * 2891336453u + 1u));
    return f32(h & 0x00ffffffu) / 16777216.0;
}

fn p3d_elapsed_sec(start_lo: u32, start_hi: u32, hz: f32) -> f32 {
    let k = exact_globals.time;
    let d_lo = k.x - start_lo;
    let borrow = select(0u, 1u, k.x < start_lo);
    let d_hi = k.y - start_hi - borrow;
    if (d_hi >= 0x80000000u) {
        return -1.0;
    }
    let ticks = f32(d_lo) + f32(d_hi) * 4294967296.0 + f32(k.z) / 256.0;
    return ticks / max(hz, 1.0);
}

@vertex
fn p3d_vertex(@builtin(vertex_index) vid: u32, @builtin(instance_index) instance: u32) -> P3dOut {
    var out: P3dOut;
    out.position = vec4f(0.0, 0.0, 0.0, 1.0);
    out.uv = vec2f(0.0);
    out.colour = vec4f(0.0);
    out.shape = 0u;

    let record = exact_record(instance);
    let p = p3d_payloads[record.payload].v;
    let count = u32(p[7].z);
    let particle = vid / 6u;
    if (particle >= count) {
        return out;
    }

    let corner_idx = array<u32, 6>(0u, 1u, 2u, 0u, 2u, 3u)[vid % 6u];
    let corner = array<vec2f, 4>(
        vec2f(-1.0, -1.0),
        vec2f(1.0, -1.0),
        vec2f(1.0, 1.0),
        vec2f(-1.0, 1.0),
    )[corner_idx];

    let flags = u32(p[8].x);
    let looping = (flags & 1u) != 0u;
    let world_space = (flags & 2u) != 0u;
    let fade_in = (flags & 4u) != 0u;

    let start_lo = bitcast<u32>(p[7].x);
    let start_hi = bitcast<u32>(p[7].y);
    let seed = bitcast<u32>(p[7].w);
    let hz = p[6].z;
    let life_min = max(p[6].x, 0.05);
    let life_max = max(p[6].y, life_min);

    let r0 = p3d_rand(seed, particle, 0u);
    let r1 = p3d_rand(seed, particle, 1u);
    let r2 = p3d_rand(seed, particle, 2u);
    let r3 = p3d_rand(seed, particle, 3u);
    let r4 = p3d_rand(seed, particle, 4u);
    let r5 = p3d_rand(seed, particle, 5u);
    let r6 = p3d_rand(seed, particle, 6u);
    let r7 = p3d_rand(seed, particle, 7u);

    let life = mix(life_min, life_max, r0);
    let elapsed = p3d_elapsed_sec(start_lo, start_hi, hz);
    if (elapsed < 0.0) {
        return out;
    }

    var age: f32;
    var cycle: u32 = 0u;
    if (looping) {
        let phase_t = elapsed + r1 * life;
        cycle = u32(floor(phase_t / life));
        age = fract(phase_t / life) * life;
    } else {
        age = elapsed;
        if (age >= life) {
            return out;
        }
    }

    let u = clamp(age / life, 0.0, 1.0);
    let s_seed = seed ^ (cycle * 1597334677u);
    let sx = p3d_rand(s_seed, particle, 10u) * 2.0 - 1.0;
    let sy = p3d_rand(s_seed, particle, 11u) * 2.0 - 1.0;
    let sz = p3d_rand(s_seed, particle, 12u) * 2.0 - 1.0;

    let ext = p[0].xyz;
    let spawn_kind = u32(p[0].w);
    var offset = vec3f(sx * ext.x, sy * ext.y, sz * ext.z);
    if (spawn_kind == 1u) {
        // Sphere
        let theta = r2 * 6.2831853;
        let z = r3 * 2.0 - 1.0;
        let rad = sqrt(max(1.0 - z * z, 0.0)) * pow(r4, 0.3333333);
        offset = vec3f(rad * cos(theta), z * pow(r4, 0.3333333), rad * sin(theta)) * ext;
    } else if (spawn_kind == 2u) {
        // Cone base disk
        let theta = r2 * 6.2831853;
        let rad = sqrt(r3);
        offset = vec3f(rad * cos(theta) * ext.x, 0.0, rad * sin(theta) * ext.z);
    }

    let vel_base = p[1].xyz;
    let spread = p[1].w;
    let v_dir = normalize(vec3f(r5 * 2.0 - 1.0, r6 * 2.0 - 1.0, r7 * 2.0 - 1.0) + vec3f(1e-4));
    let v0 = vel_base + v_dir * (spread * (0.35 + 0.65 * r2));

    let accel = p[2].xyz;
    let drag = max(p[2].w, 0.0);
    let turb = p[5].w;

    // Closed-form damped ballistic trajectory: x(t) = x0 + v0 * (1 - e^-kt)/k + 0.5*a*t^2.
    var disp: vec3f;
    var vel_now: vec3f;
    if (drag > 0.001) {
        let e = exp(-drag * age);
        let factor = (1.0 - e) / drag;
        disp = v0 * factor + accel * (0.5 * age * age);
        vel_now = v0 * e + accel * age;
    } else {
        disp = v0 * age + accel * (0.5 * age * age);
        vel_now = v0 + accel * age;
    }

    if (turb > 0.001) {
        let wt = age * 2.4 + r1 * 6.2831853;
        disp += vec3f(sin(wt + r2 * 6.28), cos(wt * 0.8 + r3 * 6.28) * 0.5, cos(wt + r4 * 6.28)) * turb;
    }

    var origin = p[8].yzw;
    if (!world_space) {
        let pose = exact_pose(record.pose);
        origin = pose.translation;
    }
    let world = origin + offset + disp;

    let size = mix(p[5].x, p[5].y, u);
    let stretch = max(p[5].z, 1.0);
    let m = exact_globals.view_proj;
    let cam_right = normalize(vec3f(m[0].x, m[1].x, m[2].x));
    let cam_up = normalize(vec3f(m[0].y, m[1].y, m[2].y));

    var axis_x = cam_right;
    var axis_y = cam_up;
    var half_x = size * 0.5;
    var half_y = size * 0.5;

    if (stretch > 1.01) {
        let vr = dot(vel_now, cam_right);
        let vu = dot(vel_now, cam_up);
        let vlen = length(vec2f(vr, vu));
        if (vlen > 1e-4) {
            let dir2 = vec2f(vr, vu) / vlen;
            axis_y = cam_right * dir2.x + cam_up * dir2.y;
            axis_x = cam_right * dir2.y - cam_up * dir2.x;
            half_y = size * 0.5 * stretch;
        }
    }

    let vertex_world = world + axis_x * (corner.x * half_x) + axis_y * (corner.y * half_y);
    out.position = exact_clip(vertex_world);
    out.uv = corner;

    var col = mix(p[3], p[4], u);
    if (fade_in) {
        col.a *= smoothstep(0.0, 0.14, u) * smoothstep(1.0, 0.72, u);
    } else {
        col.a *= smoothstep(1.0, 0.65, u);
    }
    out.colour = col;
    out.shape = u32(p[6].w);
    return out;
}

@fragment
fn p3d_fragment(in: P3dOut) -> @location(0) vec4f {
    let p = in.uv;
    let r2 = dot(p, p);
    var mask: f32;
    if (in.shape == 0u) {
        // Soft radial glow (fireflies, pollen, dust)
        mask = exp(-r2 * 3.4) * smoothstep(1.0, 0.15, r2);
    } else if (in.shape == 1u) {
        // Crisp droplet / clod
        mask = smoothstep(1.0, 0.35, r2);
    } else if (in.shape == 2u) {
        // Stretched rain / splash streak
        let across = smoothstep(1.0, 0.15, abs(p.x));
        let along = smoothstep(1.0, 0.1, abs(p.y));
        mask = across * along;
    } else {
        // 4-point sparkle star
        let core = exp(-r2 * 6.0);
        let h_ray = exp(-abs(p.y) * 9.0) * smoothstep(1.0, 0.0, abs(p.x));
        let v_ray = exp(-abs(p.x) * 9.0) * smoothstep(1.0, 0.0, abs(p.y));
        mask = clamp(core + 0.75 * max(h_ray, v_ray), 0.0, 1.0);
    }
    let alpha = in.colour.a * mask;
    if (alpha <= 0.004) {
        discard;
    }
    return vec4f(min(in.colour.rgb, vec3f(60000.0)), alpha);
}
