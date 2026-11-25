// Lit solids: physically based, metallic and roughness, in linear light with
// physical units. The model is the glTF 2.0 metallic-roughness model as its
// specification's appendix B states it (Khronos, "glTF 2.0 Specification",
// appendix B, "BRDF Implementation"): a microfacet lobe (GGX distribution,
// height-correlated masking, the fifth-power Fresnel approximation) over a
// diffuse lobe of base / pi, which a dielectric weights by one minus its
// Fresnel term and a metal does not have; times illuminance in lux and the
// cosine. The sky lights a surface by a hemisphere for its diffuse part and by
// the sky in its mirror direction for its glossy part, each weighted by the
// lobe's reflectance integrated over the hemisphere (the split-sum
// approximation, from the course notes "Physically Based Shading in Theory and
// Practice", SIGGRAPH 2013): the dielectric's diffuse light by one minus it.

const LIT_PI: f32 = 3.14159265;
// The lights' payload: the producer's first.
const LIT_LIGHTS: u32 = 0u;
// The largest value written: under half precision's largest finite value.
const LIT_MAX: f32 = 60000.0;

// A material, or the lights of a world (see `producer.rs` for each slot).
struct LitPayload {
    v: array<vec4f, 8>,
}
@group(1) @binding(0) var<storage, read> lit_payloads: array<LitPayload>;

struct LitOut {
    @builtin(position) position: vec4f,
    @location(0) world: vec3f,
    @location(1) normal: vec3f,
    @location(2) colour: vec4f,
    @location(3) @interpolate(flat) material: u32,
}

fn lit_rotate(q: vec4f, v: vec3f) -> vec3f {
    return v + 2.0 * cross(q.xyz, cross(q.xyz, v) + q.w * v);
}

@vertex
fn lit_vertex(@location(0) at: vec3f, @location(1) normal: vec3f,
    @location(2) colour: vec4f, @builtin(instance_index) instance: u32) -> LitOut {
    let record = exact_record(instance);
    let pose = exact_pose(record.pose);
    var out: LitOut;
    out.world = exact_world(pose, at);
    out.position = exact_clip(out.world);
    // A normal scales by the inverse of the pose's scale. A mirrored owner's
    // solid is drawn from its triangles reversed, so `front_facing` still
    // names the face this normal leaves.
    out.normal = lit_rotate(pose.rotation, normal / pose.scale);
    out.colour = colour;
    out.material = record.payload;
    return out;
}

fn lit_det(a: vec3f, b: vec3f, c: vec3f) -> f32 {
    return dot(a, cross(b, c));
}

// The vector orthogonal to three of four dimensions.
fn lit_cross4(a: vec4f, b: vec4f, c: vec4f) -> vec4f {
    return vec4f(lit_det(a.yzw, b.yzw, c.yzw), -lit_det(a.xzw, b.xzw, c.xzw),
        lit_det(a.xyw, b.xyw, c.xyw), -lit_det(a.xyz, b.xyz, c.xyz));
}

// The camera, from the pass's matrix: the point clip x, y and w all vanish at.
// Its w is zero for an orthographic lens, and its xyz then points at the camera.
fn lit_eye() -> vec4f {
    let m = transpose(exact_globals.view_proj);
    let e = lit_cross4(m[0], m[1], m[3]);
    return select(e, -e, dot(m[2], e) < 0.0);
}

// The world point, homogeneous, that lands at normalized x, y and depth z.
fn lit_point(m: mat4x4f, x: f32, y: f32, z: f32) -> vec4f {
    let p = lit_cross4(m[0] - x * m[3], m[1] - y * m[3], m[2] - z * m[3]);
    return select(p, -p, dot(m[3], p) < 0.0);
}

fn lit_sky(d: vec3f) -> vec3f {
    let l = lit_payloads[LIT_LIGHTS].v;
    if (d.y >= 0.0) {
        return mix(l[5].rgb, l[4].rgb, sqrt(d.y));
    }
    return mix(l[5].rgb, l[6].rgb, sqrt(-d.y));
}

// What the hemisphere around a normal gives a diffuse surface: the ground's
// below, the mean of zenith and horizon above.
fn lit_hemisphere(y: f32) -> vec3f {
    let l = lit_payloads[LIT_LIGHTS].v;
    return mix(l[6].rgb, (l[4].rgb + l[5].rgb) * 0.5, 0.5 + 0.5 * y);
}

// The glossy lobe's reflectance integrated over the hemisphere, as a scale and
// a bias of F0: the analytic fit of the split-sum's second term published in
// "Physically Based Shading on Mobile" (2014), which fits the GGX lobe of the
// course notes above.
fn lit_env(rough: f32, nv: f32) -> vec2f {
    let r = rough * vec4f(-1.0, -0.0275, -0.572, 0.022) + vec4f(1.0, 0.0425, 1.04, -0.04);
    let a = min(r.x * r.x, exp2(-9.28 * nv)) * r.x + r.y;
    return vec2f(-1.04, 1.04) * a + r.zw;
}

fn lit_direct(n: vec3f, v: vec3f, l: vec3f, lux: vec3f, base: vec3f, metallic: f32,
    alpha: f32) -> vec3f {
    let nl = dot(n, l);
    if (nl <= 0.0) {
        return vec3f(0.0);
    }
    let h = normalize(l + v);
    let nv = max(dot(n, v), 0.0001);
    let nh = max(dot(n, h), 0.0);
    let k = 1.0 - max(dot(v, h), 0.0);
    let a2 = alpha * alpha;
    let dd = nh * nh * (a2 - 1.0) + 1.0;
    let distribution = a2 / (LIT_PI * dd * dd);
    let visible = 0.5 / (nl * sqrt(nv * nv * (1.0 - a2) + a2) + nv * sqrt(nl * nl * (1.0 - a2) + a2));
    let k5 = k * k * k * k * k;
    let f0 = mix(vec3f(0.04), base, metallic);
    let fresnel = f0 + (vec3f(1.0) - f0) * k5;
    // What a dielectric reflects at this angle; its diffuse light is the rest.
    let fd = 0.04 + 0.96 * k5;
    let diffuse = (1.0 - metallic) * (1.0 - fd) * base / LIT_PI;
    return (diffuse + distribution * visible * fresnel) * lux * nl;
}

// Where the ray through a fragment starts: the camera under a perspective lens;
// under an orthographic one, the point on the camera's plane the fragment lies
// before, which the render core's orthographic depth puts at one half.
fn lit_origin(e: vec4f, world: vec3f) -> vec3f {
    if (e.w > 0.0) {
        return e.xyz / e.w;
    }
    let clip = exact_globals.view_proj * vec4f(world, 1.0);
    let m = transpose(exact_globals.view_proj);
    let p = lit_point(m, clip.x / clip.w, clip.y / clip.w, 0.5);
    return p.xyz / p.w;
}

fn lit_shade(in: LitOut, front: bool) -> vec4f {
    let m = lit_payloads[in.material].v;
    let l = lit_payloads[LIT_LIGHTS].v;
    let base = m[0].rgb * in.colour.rgb;
    let metallic = m[1].w;
    let rough = clamp(m[2].x, 0.045, 1.0);
    let alpha = rough * rough;
    let e = lit_eye();
    let v = normalize(e.xyz - in.world * e.w);
    var n = normalize(in.normal);
    if (!front) {
        n = -n;
    }
    var c = m[1].rgb;
    c += lit_direct(n, v, l[0].xyz, l[1].rgb * l[0].w, base, metallic, alpha);
    c += lit_direct(n, v, l[2].xyz, l[3].rgb * l[2].w, base, metallic, alpha);
    let nv = max(dot(n, v), 0.0001);
    let r = reflect(-v, n);
    let glossy = mix(lit_sky(r), lit_hemisphere(r.y), rough);
    let ab = lit_env(rough, nv);
    let f0 = mix(vec3f(0.04), base, metallic);
    // What a dielectric reflects of the sky; its diffuse light is the rest.
    let ed = 0.04 * ab.x + ab.y;
    let diffuse = (1.0 - metallic) * (1.0 - ed) * base * lit_hemisphere(n.y);
    let ambient = diffuse + glossy * (f0 * ab.x + ab.y);
    c += ambient * l[4].w;
    // Fog by distance, thinning with height, along the ray from its origin.
    let eye = lit_origin(e, in.world);
    let far = distance(in.world, eye);
    var optical = l[5].w * far;
    let k = max(l[6].w * (in.world.y - eye.y), -80.0);
    if (l[6].w > 0.0) {
        var spread = 1.0;
        if (abs(k) > 0.0001) {
            spread = (1.0 - exp(-k)) / k;
        }
        optical = l[5].w * exp(-l[6].w * (eye.y - l[7].x)) * far * spread;
    }
    c = mix(c, l[5].rgb, 1.0 - exp(-optical));
    return vec4f(min(c, vec3f(LIT_MAX)), 1.0);
}

@fragment
fn lit_opaque(in: LitOut, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    return lit_shade(in, front);
}

@fragment
fn lit_cutout(in: LitOut, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    if (lit_payloads[in.material].v[0].a * in.colour.a < lit_payloads[in.material].v[2].y) {
        discard;
    }
    return lit_shade(in, front);
}

struct LitSky {
    @builtin(position) position: vec4f,
}

// One triangle over the whole target, at the far plane.
@vertex
fn lit_sky_vertex(@location(0) at: vec2f) -> LitSky {
    var out: LitSky;
    out.position = vec4f(at, 0.0, 1.0);
    return out;
}

@fragment
fn lit_sky_fragment(in: LitSky) -> @location(0) vec4f {
    let size = exact_globals.viewport;
    let x = in.position.x / size.x * 2.0 - 1.0;
    let y = 1.0 - in.position.y / size.y * 2.0;
    let m = transpose(exact_globals.view_proj);
    let far = lit_point(m, x, y, 0.0);
    let near = lit_point(m, x, y, 1.0);
    let d = normalize(far.xyz * near.w - near.xyz * far.w);
    var c = lit_sky(d);
    let l = lit_payloads[LIT_LIGHTS].v;
    if (l[0].w > 0.0 && l[1].w > 0.0 && dot(d, l[0].xyz) > cos(l[1].w)) {
        c += l[1].rgb * l[0].w / (LIT_PI * l[1].w * l[1].w);
    }
    return vec4f(min(c, vec3f(LIT_MAX)), 1.0);
}
