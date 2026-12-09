// Opt-in local-light shadow atlas sampling (`LLP 1232.004`).
struct LitLocalTile {
    view_proj: mat4x4f,
    rect: vec4f,
    params: vec4f,
}
@group(1) @binding(16) var<storage, read> lit_local_tiles: array<LitLocalTile>;

fn lit_local_shadow(l: LitLamp, world_pos: vec3f, n: vec3f, material: u32) -> f32 {
    if (lit_payloads[material].v[2].z != 0.0) {
        return 1.0;
    }
    let count = u32(l.cone.z + 0.5);
    if (count == 0u) {
        return 1.0;
    }
    var tile_index = u32(l.cone.y + 0.5);
    if (count == 6u) {
        let d = world_pos - l.position.xyz;
        let ad = abs(d);
        var face = 0u;
        if (ad.x >= ad.y && ad.x >= ad.z) {
            face = select(1u, 0u, d.x >= 0.0);
        } else if (ad.y >= ad.z) {
            face = select(3u, 2u, d.y >= 0.0);
        } else {
            face = select(5u, 4u, d.z >= 0.0);
        }
        tile_index += face;
    }
    let tile = lit_local_tiles[tile_index];
    let biased = world_pos + n * tile.params.y;
    let clip = tile.view_proj * vec4f(biased, 1.0);
    if (clip.w <= 0.0) {
        return 1.0;
    }
    let ndc = clip.xyz / clip.w;
    let uv = vec2f(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0 || ndc.z < 0.0 || ndc.z > 1.0) {
        return 1.0;
    }
    let t = tile.params.z;
    let safe_uv = clamp(uv, vec2f(1.5 * t), vec2f(1.0 - 1.5 * t));
    let z = clamp(ndc.z + tile.params.x, 0.0, 1.0);
    let r = 0.75 * t;
    let o0 = vec2f(0.38268, 0.92388) * r;
    let o1 = vec2f(-0.92388, 0.38268) * r;
    let u0 = tile.rect.xy + (safe_uv + o0) * tile.rect.zw;
    let u1 = tile.rect.xy + (safe_uv - o0) * tile.rect.zw;
    let u2 = tile.rect.xy + (safe_uv + o1) * tile.rect.zw;
    let u3 = tile.rect.xy + (safe_uv - o1) * tile.rect.zw;
    return 0.25 * (
        textureSampleCompareLevel(lit_local_atlas, lit_compare, u0, z)
        + textureSampleCompareLevel(lit_local_atlas, lit_compare, u1, z)
        + textureSampleCompareLevel(lit_local_atlas, lit_compare, u2, z)
        + textureSampleCompareLevel(lit_local_atlas, lit_compare, u3, z)
    );
}
