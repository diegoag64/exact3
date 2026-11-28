// Three affine rows per matrix, contiguous within each instance's reserved run.
struct AnimatedMatrix { x: vec4f, y: vec4f, z: vec4f, }
struct AnimatedWeight { joints: u32, x: f32, y: f32, z: f32, w: f32, }
struct AnimatedWeights { stride: u32, values: array<AnimatedWeight>, }
struct AnimatedVertex { position: vec3f, normal: vec3f, mirror: u32, }
@group(1) @binding(12) var<storage, read> animated_rows: array<AnimatedMatrix>;
@group(1) @binding(13) var<storage, read> animated_weights: AnimatedWeights;

fn animated_deform(instance: u32, material: u32, vertex: u32, position: vec3f, normal: vec3f) -> AnimatedVertex {
    let first = u32(lit_payloads[instance].v[4].x) * animated_weights.stride;
    let binding = lit_payloads[material].v[4];
    var matrix = animated_rows[first + u32(binding.x)];
    if (binding.z >= 0.0) {
        let w = animated_weights.values[u32(binding.z) + vertex];
        let weights = vec4f(w.x, w.y, w.z, w.w);
        matrix = AnimatedMatrix(vec4f(0.0), vec4f(0.0), vec4f(0.0));
        for (var i = 0u; i < 4u; i++) {
            let joint = (w.joints >> (i * 8u)) & 255u;
            let m = animated_rows[first + u32(binding.y) + joint];
            matrix.x += m.x * weights[i];
            matrix.y += m.y * weights[i];
            matrix.z += m.z * weights[i];
        }
    }
    let x = vec3f(matrix.x.x, matrix.y.x, matrix.z.x);
    let y = vec3f(matrix.x.y, matrix.y.y, matrix.z.y);
    let z = vec3f(matrix.x.z, matrix.y.z, matrix.z.z);
    let outward = select(1.0, -1.0, dot(x, cross(y, z)) < 0.0);
    let p = vec4f(position, 1.0);
    return AnimatedVertex(vec3f(dot(matrix.x, p), dot(matrix.y, p), dot(matrix.z, p)),
        (cross(y, z) * normal.x + cross(z, x) * normal.y + cross(x, y) * normal.z) * outward, u32(binding.z < 0.0 && outward < 0.0));
}
