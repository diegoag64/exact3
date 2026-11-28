use super::*;

pub(crate) struct VolumeMoment {
    pub volume: f32,
    pub centre: V,
    pub inertia: Mat3Sym,
}

impl Geometry {
    /// Volume, centroid and central inertia at unit density, of the shape with
    /// every length multiplied by `scale`, a power of two: a scaling that
    /// changes no rounding, chosen so that tiny or huge shapes keep their
    /// moments representable.
    pub(crate) fn volume_moment(&self, scale: f32) -> Option<VolumeMoment> {
        let (volume, inertia) = match self.kind {
            Kind::Box(h) => {
                let h = h * scale;
                let volume = 8. * h.x * h.y * h.z;
                let v = volume / 3.;
                let [x, y, z] = array(h * h);
                (volume, [v * (y + z), v * (x + z), v * (x + y), 0., 0., 0.])
            }
            Kind::Round { radius: r, half: h } => {
                let (r, h) = (r * scale, h * scale);
                let disk = std::f32::consts::PI * r * r;
                let ball = (4. / 3.) * disk * r;
                let tube = 2. * h * disk;
                let axial = r * r * (0.4 * ball + 0.5 * tube);
                let transverse = ball * (0.4 * r * r + h * h + 0.75 * r * h)
                    + tube * (0.25 * r * r + (h * h) / 3.);
                (ball + tube, [transverse, axial, transverse, 0., 0., 0.])
            }
            Kind::Hull(_) => return Some(self.hull_moment(scale)),
            Kind::Empty | Kind::Mesh(_) => return None,
        };
        Some(VolumeMoment {
            volume,
            centre: self.centre * scale,
            inertia,
        })
    }

    fn hull_moment(&self, scale: f32) -> VolumeMoment {
        let point = |i| self.point(i) * scale;
        let origin = point(0);
        let mut volume = 0.;
        let mut first = V::ZERO;
        let mut second = [0.; 6];
        for face in 0..self.face_count() {
            let indices = self.face(face);
            let a = point(indices[0]) - origin;
            for edge in indices[1..].windows(2) {
                let b = point(edge[0]) - origin;
                let c = point(edge[1]) - origin;
                let tetrahedron = a.dot(b.cross(c)) / 6.;
                let sum = a + b + c;
                volume += tetrahedron;
                first += sum * (tetrahedron / 4.);
                let a = products(a);
                let b = products(b);
                let c = products(c);
                let sum = products(sum);
                for (i, integral) in second.iter_mut().enumerate() {
                    *integral += (a[i] + b[i] + c[i] + sum[i]) * (tetrahedron / 20.);
                }
            }
        }
        let centroid = first / volume;
        let shift = products(centroid);
        let [xx, yy, zz, xy, xz, yz] = std::array::from_fn(|i| second[i] - volume * shift[i]);
        VolumeMoment {
            volume,
            centre: origin + centroid,
            inertia: [yy + zz, xx + zz, xx + yy, -xy, -xz, -yz],
        }
    }
}

fn products(v: V) -> [f32; 6] {
    [
        v.x * v.x,
        v.y * v.y,
        v.z * v.z,
        v.x * v.y,
        v.x * v.z,
        v.y * v.z,
    ]
}
