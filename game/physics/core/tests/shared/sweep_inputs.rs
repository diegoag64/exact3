//! Inputs for reproducible swept trajectories.
use exact_game_collide::Shape;
use exact_game_math::{Pose, Quat, Vec3};

pub(crate) type D = [f64; 3];
pub(crate) fn d3(v: Vec3) -> D {
    [v.x as f64, v.y as f64, v.z as f64]
}
pub(crate) fn add(a: D, b: D) -> D {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub(crate) fn mul(a: D, s: f64) -> D {
    [a[0] * s, a[1] * s, a[2] * s]
}
pub(crate) fn dot(a: D, b: D) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub(crate) fn len(a: D) -> f64 {
    dot(a, a).sqrt()
}

/// A rotation's columns, from the quaternion normalized in binary64.
pub(crate) fn columns(q: Quat) -> [D; 3] {
    let (w, x, y, z) = (q.w as f64, q.x as f64, q.y as f64, q.z as f64);
    let n = (w * w + x * x + y * y + z * z).sqrt();
    let (w, x, y, z) = (w / n, x / n, y / n, z / n);
    [
        [
            1. - 2. * (y * y + z * z),
            2. * (x * y + w * z),
            2. * (x * z - w * y),
        ],
        [
            2. * (x * y - w * z),
            1. - 2. * (x * x + z * z),
            2. * (y * z + w * x),
        ],
        [
            2. * (x * z + w * y),
            2. * (y * z - w * x),
            1. - 2. * (x * x + y * y),
        ],
    ]
}
pub(crate) fn turn(m: [D; 3], v: D) -> D {
    add(add(mul(m[0], v[0]), mul(m[1], v[1])), mul(m[2], v[2]))
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Form {
    Box(D),
    Ball(f64),
    /// Radius and half height along local Y.
    Capsule(f64, f64),
}
impl Form {
    pub(crate) fn shape(self) -> Shape {
        match self {
            Form::Box(h) => Shape::Box {
                half: Vec3::new(h[0] as f32, h[1] as f32, h[2] as f32),
            },
            Form::Ball(r) => Shape::Sphere { radius: r as f32 },
            Form::Capsule(r, h) => Shape::Capsule {
                radius: r as f32,
                half_height: h as f32,
            },
        }
    }
    pub(crate) fn extent(self) -> f64 {
        match self {
            Form::Box(h) => len(h),
            Form::Ball(r) => r,
            Form::Capsule(r, h) => r + h,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Placed {
    pub(crate) form: Form,
    pub(crate) c: D,
    pub(crate) a: [D; 3],
}
impl Placed {
    pub(crate) fn new(form: Form, root: Pose, local: Pose) -> Self {
        let r = columns(root.rotation);
        let l = columns(local.rotation);
        Self {
            form,
            c: add(d3(root.translation), turn(r, d3(local.translation))),
            a: [turn(r, l[0]), turn(r, l[1]), turn(r, l[2])],
        }
    }
    pub(crate) fn world(&self, q: D) -> D {
        add(self.c, turn(self.a, q))
    }
    pub(crate) fn local_samples(&self) -> Vec<D> {
        let mut out = vec![[0.; 3]];
        match self.form {
            Form::Box(h) => {
                let m = 6;
                for i in 0..=m {
                    for j in 0..=m {
                        let u = -1. + 2. * i as f64 / m as f64;
                        let v = -1. + 2. * j as f64 / m as f64;
                        for axis in 0..3 {
                            for s in [-1., 1.] {
                                let mut q = [0.; 3];
                                q[axis] = s * h[axis];
                                q[(axis + 1) % 3] = u * h[(axis + 1) % 3];
                                q[(axis + 2) % 3] = v * h[(axis + 2) % 3];
                                out.push(q);
                            }
                        }
                    }
                }
            }
            Form::Ball(r) => out.extend(sphere_directions().into_iter().map(|d| mul(d, r))),
            Form::Capsule(r, h) => {
                let rings = 9;
                for k in 0..=rings {
                    let at = [0., -h + 2. * h * k as f64 / rings as f64, 0.];
                    for d in sphere_directions() {
                        out.push(add(at, mul(d, r)));
                    }
                }
            }
        }
        out
    }
    pub(crate) fn samples(&self) -> Vec<D> {
        self.local_samples()
            .into_iter()
            .map(|q| self.world(q))
            .collect()
    }
}
pub(crate) fn sphere_directions() -> Vec<D> {
    let n = 96;
    let golden = std::f64::consts::PI * (3. - 5f64.sqrt());
    let mut v: Vec<D> = (0..n)
        .map(|i| {
            let y = 1. - 2. * (i as f64 + 0.5) / n as f64;
            let r = (1. - y * y).sqrt();
            let t = golden * i as f64;
            [r * t.cos(), y, r * t.sin()]
        })
        .collect();
    for axis in 0..3 {
        for s in [-1., 1.] {
            let mut d = [0.; 3];
            d[axis] = s;
            v.push(d);
        }
    }
    v
}
/// A body of the scene: its parts in its own frame, its pose and motion.
#[derive(Clone)]
pub(crate) struct Solid {
    pub parts: Vec<(Form, Pose)>,
    pub pose: Pose,
    pub dynamic: bool,
    pub v: Vec3,
    pub w: Vec3,
    pub friction: f32,
    pub restitution: f32,
}
#[derive(Clone)]
pub(crate) struct Case {
    pub solids: Vec<Solid>,
    pub mesh: Option<(Vec<Vec3>, Vec<[u32; 3]>)>,
    pub gravity: Vec3,
    pub ticks: u32,
}

pub(crate) fn scaled(q: Quat, s: f32) -> Quat {
    Quat {
        w: q.w * s,
        x: q.x * s,
        y: q.y * s,
        z: q.z * s,
    }
}

/// SplitMix64: a scene's draws from its family seed.
pub(crate) struct Draw(u64);
impl Draw {
    pub fn new(family: u64, scene: u64) -> Self {
        Self(family.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ scene.wrapping_add(0xD1B5_4A32_D192_ED03))
    }
    pub(crate) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    pub fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
    pub fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.unit()
    }
    pub fn log(&mut self, lo: f32, hi: f32) -> f32 {
        (lo.ln() + (hi.ln() - lo.ln()) * self.unit()).exp()
    }
    pub fn pick(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    pub fn coin(&mut self) -> bool {
        self.next() & 1 == 1
    }
    pub fn direction(&mut self) -> Vec3 {
        loop {
            let v = Vec3::new(
                self.range(-1., 1.),
                self.range(-1., 1.),
                self.range(-1., 1.),
            );
            let l = v.length();
            if l > 0.1 && l <= 1. {
                return v / l;
            }
        }
    }
    pub fn rotation(&mut self) -> Quat {
        Quat::from_axis_angle(self.direction(), self.range(0., std::f32::consts::TAU))
    }
    pub fn form(&mut self, size: f32) -> Form {
        let s = size as f64;
        match self.pick(3) {
            0 => Form::Box([
                s * self.range(0.3, 1.) as f64,
                s * self.range(0.3, 1.) as f64,
                s * self.range(0.3, 1.) as f64,
            ]),
            1 => Form::Ball(s * self.range(0.3, 1.) as f64),
            _ => Form::Capsule(
                s * self.range(0.2, 0.6) as f64,
                s * self.range(0.2, 1.) as f64,
            ),
        }
    }
}

pub(crate) fn fixed(form: Form, pose: Pose) -> Solid {
    Solid {
        parts: vec![(form, Pose::IDENTITY)],
        pose,
        dynamic: false,
        v: Vec3::ZERO,
        w: Vec3::ZERO,
        friction: 0.5,
        restitution: 0.,
    }
}
pub(crate) fn moving(form: Form, pose: Pose, v: Vec3, w: Vec3, d: &mut Draw) -> Solid {
    Solid {
        parts: vec![(form, Pose::IDENTITY)],
        pose,
        dynamic: true,
        v,
        w,
        friction: d.range(0., 1.),
        restitution: if d.coin() { 0. } else { d.range(0., 0.6) },
    }
}
pub(crate) fn at(translation: Vec3, rotation: Quat) -> Pose {
    Pose {
        translation,
        rotation,
        ..Pose::IDENTITY
    }
}
pub(crate) fn lowest(form: Form, rotation: Quat) -> f32 {
    let p = Placed::new(form, at(Vec3::ZERO, rotation), Pose::IDENTITY);
    p.samples()
        .into_iter()
        .map(|q| q[1])
        .fold(f64::INFINITY, f64::min) as f32
}
pub(crate) fn gravity(d: &mut Draw) -> Vec3 {
    if d.coin() {
        Vec3::new(0., -9.81, 0.)
    } else {
        Vec3::ZERO
    }
}
pub(crate) fn spin(d: &mut Draw, most: f32) -> Vec3 {
    if d.coin() {
        Vec3::ZERO
    } else {
        d.direction() * d.log(0.1, most)
    }
}

pub(crate) type Family = (&'static str, fn(&mut Draw) -> Case, u64);
