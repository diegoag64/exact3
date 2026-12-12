@group(0) @binding(0) var<uniform> camera: mat4x4f;

struct Vertex {
    @builtin(position) clip: vec4f,
    @location(0) color: vec3f,
}

@vertex fn vs(@location(0) position: vec3f, @location(1) color: vec3f) -> Vertex {
    return Vertex(camera * vec4f(position, 1.), color);
}

@fragment fn fs(v: Vertex) -> @location(0) vec4f {
    return vec4f(v.color, 1.);
}
