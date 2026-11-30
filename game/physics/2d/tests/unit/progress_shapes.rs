use super::*;
impl Proxy {
    pub(crate) fn material_shapes(&self, pose: Pose) -> Vec<crate::ccd::clearance::Solid> {
        use crate::ccd::clearance::*;
        let g = self.source.as_deref().unwrap_or(&self.parts);
        (0..g.len())
            .map(|i| {
                let h = g.part(i);
                let points =
                    h.v.iter()
                        .map(|&v| authored(pose, self.inputs.relative, space(v)))
                        .collect();
                let faces = (2..h.v.len()).map(|j| [0, j - 1, j]).collect();
                Solid {
                    points,
                    faces,
                    radius: f64::from(h.radius),
                    volume: false,
                }
            })
            .collect()
    }
}
