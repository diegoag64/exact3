// A pane covers what is behind it by its alpha.
fn lit_pane(in: LitOut, c: vec4f) -> vec4f {
    return vec4f(c.rgb, lit_payloads[in.material].v[0].a * in.colour.a);
}

@fragment
fn lit_blended(in: LitOut, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    return lit_pane(in, lit_shade(in, front, 1.0));
}
