use super::*;

/// The bake's curves in node order, three runs per node, in TRS order.
pub struct Animation<'a> {
    pub name: &'a str,
    pub length: u32,
    pub curves: &'a [Vec<CurveKey>],
}

/// The bake's motion sections, separate from the unchanged rigid geometry layout.
pub struct Motion<'a> {
    pub nodes: &'a [RigNode<'a>],
    pub joints: &'a [Joint],
    pub clips: &'a [Animation<'a>],
    pub bindings: &'a [Binding],
    pub weights: &'a [Weights],
}

/// Writes version 2 and opens it again; refuses invalid sizes before allocating.
pub fn write(geometry: &[u8], motion: Motion<'_>) -> Result<Vec<u8>, Refused> {
    let g = ModelRecord::read(geometry)?;
    let Motion {
        nodes,
        joints,
        clips,
        bindings,
        weights,
    } = motion;
    if nodes.len() != g.counts()[4] as usize
        || joints.len() > 256
        || bindings.len() != g.counts()[2] as usize
        || clips.iter().any(|c| c.curves.len() != nodes.len() * 3)
    {
        return Err(Refused::Length);
    }
    let key_count = clips
        .iter()
        .flat_map(|c| c.curves)
        .try_fold(0usize, |sum, c| sum.checked_add(c.len()))
        .ok_or(Refused::Bound)?;
    let name_count = nodes
        .iter()
        .map(|n| n.name.len())
        .chain(clips.iter().map(|c| c.name.len()))
        .try_fold(0usize, |sum, n| sum.checked_add(n))
        .ok_or(Refused::Bound)?;
    let descriptors = nodes
        .len()
        .checked_mul(clips.len())
        .and_then(|n| n.checked_mul(3))
        .ok_or(Refused::Bound)?;
    let counts = [
        geometry.len(),
        nodes.len(),
        joints.len(),
        clips.len(),
        bindings.len(),
        weights.len(),
        descriptors,
        key_count,
        name_count,
    ];
    let size = counts
        .iter()
        .zip([1, 56, 56, 24, 8, 20, 8, 56, 1])
        .try_fold(40usize, |s, (n, w)| s.checked_add(n.checked_mul(w)?))
        .filter(|s| *s <= MAX_BYTES)
        .ok_or(Refused::Bound)?;
    let mut out = Vec::with_capacity(size);
    out.extend(b"EXAR\x05\x02\0\0");
    for n in [
        geometry.len(),
        nodes.len(),
        joints.len(),
        clips.len(),
        weights.len(),
        key_count,
        name_count,
        0,
    ] {
        word(&mut out, n as u32);
    }
    out.extend(geometry);
    let mut name_at = 0;
    for n in nodes {
        for v in [n.parent, n.source, name_at, n.name.len() as u32] {
            word(&mut out, v);
        }
        name_at += n.name.len() as u32;
        let p = n.rest;
        floats(
            &mut out,
            &[
                p.translation.x,
                p.translation.y,
                p.translation.z,
                p.rotation.x,
                p.rotation.y,
                p.rotation.z,
                p.rotation.w,
                p.scale.x,
                p.scale.y,
                p.scale.z,
            ],
        );
    }
    for j in joints {
        word(&mut out, j.node);
        word(&mut out, j.parent);
        for row in j.inverse_bind.0 {
            floats(&mut out, &row);
        }
    }
    for c in clips {
        word(&mut out, name_at);
        word(&mut out, c.name.len() as u32);
        name_at += c.name.len() as u32;
        out.extend(clip_id(c.name).to_le_bytes());
        word(&mut out, c.length);
        word(&mut out, 0);
    }
    for b in bindings {
        word(&mut out, b.node);
        word(&mut out, b.weights);
    }
    for w in weights {
        out.extend(w.joints);
        floats(&mut out, &w.weights);
    }
    let mut first = 0;
    for curve in clips.iter().flat_map(|c| c.curves) {
        word(&mut out, first);
        word(&mut out, curve.len() as u32);
        first += curve.len() as u32;
    }
    for k in clips.iter().flat_map(|c| c.curves).flatten() {
        word(&mut out, k.tick);
        word(&mut out, k.interpolation);
        for v in [&k.value, &k.out, &k.into] {
            floats(&mut out, v);
        }
    }
    for name in nodes
        .iter()
        .map(|n| n.name)
        .chain(clips.iter().map(|c| c.name))
    {
        out.extend(name.as_bytes());
    }
    AnimatedModel::read(&out)?;
    Ok(out)
}
fn word(b: &mut Vec<u8>, n: u32) {
    b.extend(n.to_le_bytes());
}
fn floats(b: &mut Vec<u8>, values: &[f32]) {
    for v in values {
        b.extend(v.to_le_bytes());
    }
}
