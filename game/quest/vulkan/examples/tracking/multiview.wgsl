@group(0) @binding(0) var<uniform> cameras: array<mat4x4f, 2>;

struct Vertex {
    @builtin(position) clip: vec4f,
    @location(0) color: vec3f,
}

@vertex fn vs(@location(0) position: vec3f, @location(1) color: vec3f,
              @builtin(view_index) view: u32) -> Vertex {
    return Vertex(cameras[view] * vec4f(position, 1.), color);
}

@fragment fn fs(v: Vertex) -> @location(0) vec4f {
    return vec4f(v.color, 1.);
}
