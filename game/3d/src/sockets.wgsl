struct SocketRow { x: vec4f, y: vec4f, z: vec4f, flag: vec4f, }
@group(1) @binding(14) var<storage, read> socket_rows: array<SocketRow>;
fn socket_row(payload: u32, attached: bool) -> SocketRow {
    if (!attached) { return SocketRow(vec4f(0.0), vec4f(0.0), vec4f(0.0), vec4f(0.0)); }
    let slot = u32(lit_payloads[payload].v[4].x);
    if (slot >= arrayLength(&socket_rows)) { return SocketRow(vec4f(0.0), vec4f(0.0), vec4f(0.0), vec4f(-1.0)); }
    return socket_rows[slot];
}
fn socket_mirrors(row: SocketRow) -> bool {
    return dot(row.x.xyz, cross(row.y.xyz, row.z.xyz)) < 0.0;
}
fn socket_point(row: SocketRow, pose: ExactPose, position: vec3f) -> vec3f {
    if (row.flag.x <= 0.0) { return exact_world(pose, position); }
    let v = vec4f(position, 1.0);
    return vec3f(dot(row.x, v), dot(row.y, v), dot(row.z, v));
}
fn socket_normal(row: SocketRow, normal: vec3f, ordinary: vec3f) -> vec3f {
    if (row.flag.x <= 0.0) { return ordinary; }
    let x = vec3f(row.x.x, row.y.x, row.z.x);
    let y = vec3f(row.x.y, row.y.y, row.z.y);
    let z = vec3f(row.x.z, row.y.z, row.z.z);
    return (cross(y, z) * normal.x + cross(z, x) * normal.y + cross(x, y) * normal.z)
        * select(1.0, -1.0, socket_mirrors(row));
}
