use super::*;
impl Proxy {
    pub(crate) fn material_shapes(&self, pose: Pose) -> Vec<crate::ccd::clearance::Solid> {
        use crate::ccd::clearance::*;
        let Some(c) = self.collider else {
            return vec![];
        };
        let point = |v: V| {
            authored(
                pose,
                self.inputs.relative,
                wide::Point::from(v) + wide::Point::from(c.offset),
            )
        };
        match &self.parts.kind {
            Kind::Empty => vec![],
            Kind::Round { radius, half } => vec![Solid {
                points: vec![point(-V::Y * *half), point(V::Y * *half)],
                faces: vec![],
                volume: false,
                radius: f64::from(*radius),
            }],
            Kind::Mesh(m) => m
                .triangles
                .iter()
                .map(|t| Solid {
                    points: t.iter().map(|&i| point(m.vertices[i as usize])).collect(),
                    faces: vec![[0, 1, 2]],
                    volume: false,
                    radius: 0.,
                })
                .collect(),
            shape => {
                let g = &self.parts;
                let raw = |i: u32| match shape {
                    Kind::Box(h) => V::new(
                        if i & 1 == 0 { -h.x } else { h.x },
                        if i & 2 == 0 { -h.y } else { h.y },
                        if i & 4 == 0 { -h.z } else { h.z },
                    ),
                    Kind::Hull(h) => h.vertices[i as usize],
                    _ => unreachable!(),
                };
                let mut faces = Vec::new();
                let mut points = Vec::new();
                for i in 0..g.face_count() {
                    let f = g.face(i);
                    let start = points.len();
                    points.extend(f.iter().map(|&v| point(raw(v))));
                    faces.extend((2..f.len()).map(|j| [start, start + j - 1, start + j]));
                }
                vec![Solid {
                    points,
                    faces,
                    radius: 0.,
                    volume: true,
                }]
            }
        }
    }
}
