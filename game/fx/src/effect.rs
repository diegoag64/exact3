use crate::Curve;
use exact_game_math::{ceil, round};

/// Index in the game's effects table; a table refuses the wrong kind or an absent id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Id(pub u32);
/// A refusal names its table row, field and remedy without formatting delivery text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub code: &'static str,
    pub effect: &'static str,
    pub field: &'static str,
    pub fix: &'static str,
}
impl Refusal {
    pub(crate) fn new(
        code: &'static str,
        effect: &'static str,
        field: &'static str,
        fix: &'static str,
    ) -> Self {
        Self {
            code,
            effect,
            field,
            fix,
        }
    }
}
/// Point, sphere, cone or box. Extents are radius; radius and height; or half widths.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub kind: u32,
    pub extents: [f32; 3],
}
/// Immutable particle content. Speeds and forces use seconds; life and jitter use ticks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Effect {
    pub count: u32,
    pub rate: f32,
    pub shape: Shape,
    pub life: f32,
    pub jitter: f32,
    pub speed: [f32; 2],
    pub spread: f32,
    pub gravity: [f32; 3],
    pub drag: f32,
    pub size: [f32; 2],
    pub size_curve: Curve,
    pub colour: [[u8; 4]; 2],
    pub colour_curve: Curve,
    pub spin: f32,
    pub stretch: f32,
    pub picture: Option<(u32, u32)>,
    pub additive: bool,
    pub world: bool,
}
macro_rules! setters {
    ($($method:ident($ty:ty) => $field:ident;)*) => {$(
        #[doc = concat!("Sets `", stringify!($field), "`; the table validates its bounds.")]
        pub const fn $method(mut self, value: $ty) -> Self { self.$field = value; self }
    )*};
}
impl Effect {
    /// A burst of `count` particles; zero and counts above 16,384 are refused at build.
    pub const fn burst(count: u32) -> Self {
        Self {
            count,
            rate: 0.0,
            shape: Shape {
                kind: 0,
                extents: [0.0; 3],
            },
            life: 60.0,
            jitter: 0.0,
            speed: [0.0; 2],
            spread: 0.0,
            gravity: [0.0; 3],
            drag: 0.0,
            size: [1.0; 2],
            size_curve: Curve::Linear,
            colour: [[255; 4]; 2],
            colour_curve: Curve::Linear,
            spin: 0.0,
            stretch: 0.0,
            picture: None,
            additive: false,
            world: false,
        }
    }
    /// A stream's maximum births per second; the table reports its drawn rate.
    pub const fn rate(rate: f32) -> Self {
        Self {
            rate,
            ..Self::burst(0)
        }
    }
    setters! { life_ticks(f32) => life; jitter(f32) => jitter; spread(f32) => spread;
    gravity([f32; 3]) => gravity; drag(f32) => drag; spin(f32) => spin;
    stretch(f32) => stretch; size_curve(Curve) => size_curve; colour_curve(Curve) => colour_curve; }
    pub const fn life(mut self, ticks: u32) -> Self {
        self.life = ticks as f32;
        self
    }
    pub const fn speed(mut self, low: f32, high: f32) -> Self {
        self.speed = [low, high];
        self
    }
    pub const fn size(mut self, from: f32, to: f32) -> Self {
        self.size = [from, to];
        self
    }
    pub const fn colour(mut self, from: [u8; 4], to: [u8; 4]) -> Self {
        self.colour = [from, to];
        self
    }
    pub const fn sphere(mut self, radius: f32) -> Self {
        self.shape = Shape {
            kind: 1,
            extents: [radius; 3],
        };
        self
    }
    pub const fn cone(mut self, radius: f32, height: f32) -> Self {
        self.shape = Shape {
            kind: 2,
            extents: [radius, height, radius],
        };
        self
    }
    pub const fn box_shape(mut self, half_widths: [f32; 3]) -> Self {
        self.shape = Shape {
            kind: 3,
            extents: half_widths,
        };
        self
    }
    pub const fn picture(mut self, cell: u32, frames: u32) -> Self {
        self.picture = Some((cell, frames));
        self
    }
    pub const fn additive(mut self) -> Self {
        self.additive = true;
        self
    }
    pub const fn world(mut self) -> Self {
        self.world = true;
        self
    }
    pub const fn definition(self) -> Definition {
        Definition::Particle(self)
    }
}
/// A bounded ribbon's content; its style's size keys are width keys.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrailEffect {
    pub points: u32,
    pub style: Effect,
    pub spacing: f32,
    pub repeat: bool,
}
impl TrailEffect {
    pub const fn points(points: u32) -> Self {
        Self {
            points,
            style: Effect::burst(1),
            spacing: 0.1,
            repeat: false,
        }
    }
    pub const fn life(mut self, ticks: u32) -> Self {
        self.style = self.style.life(ticks);
        self
    }
    pub const fn width(mut self, from: f32, to: f32) -> Self {
        self.style = self.style.size(from, to);
        self
    }
    pub const fn colour(mut self, from: [u8; 4], to: [u8; 4]) -> Self {
        self.style = self.style.colour(from, to);
        self
    }
    pub const fn curve(mut self, curve: Curve) -> Self {
        self.style.size_curve = curve;
        self.style.colour_curve = curve;
        self
    }
    pub const fn picture(mut self, cell: u32, repeat: bool) -> Self {
        self.style = self.style.picture(cell, 1);
        self.repeat = repeat;
        self
    }
    pub const fn additive(mut self) -> Self {
        self.style = self.style.additive();
        self
    }
    setters! { spacing(f32) => spacing; }
    pub const fn definition(self) -> Definition {
        Definition::Trail(self)
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Definition {
    Particle(Effect),
    Trail(TrailEffect),
}
#[derive(Clone, Copy, Debug)]
pub struct Named {
    pub name: &'static str,
    pub definition: Definition,
}
impl Named {
    pub const fn new(name: &'static str, definition: Definition) -> Self {
        Self { name, definition }
    }
}
/// Declares handles and `EFFECTS`, in declaration order; no constructor registers it.
#[macro_export]
macro_rules! effects {
    ($($vis:vis $name:ident = $value:expr;)*) => {
        const _: () = { #[allow(non_camel_case_types, dead_code)] enum Index { $($name),* } };
        $crate::effects!(@ids [] $($vis $name = $value;)*);
        pub const EFFECTS: &[$crate::Named] = &[$($crate::Named::new(stringify!($name), ($value).definition())),*];
    };
    (@ids [$($seen:ident),*]) => {};
    (@ids [$($seen:ident),*] $vis:vis $name:ident = $value:expr; $($rest:tt)*) => {
        $vis const $name: $crate::Id = $crate::Id(<[&str]>::len(&[$(stringify!($seen)),*]) as u32);
        $crate::effects!(@ids [$($seen,)* $name] $($rest)*);
    };
}
/// Validated interval: `m` births spread over `q` steps. Period and offsets fit 24 bits.
#[derive(Clone, Debug)]
pub struct Compiled {
    pub name: &'static str,
    pub effect: Effect,
    pub hz: u32,
    pub q: u32,
    pub m: u32,
    pub slots: u32,
    pub period: u32,
    pub longest: u32,
    pub drawn_rate: f32,
}
impl Compiled {
    /// Drag-free envelope, including the quad and velocity stretch.
    /// Culling stays conservative; heavy drag can make this 240 times the travel.
    pub fn reach(&self, extent: f32) -> [f32; 3] {
        let e = self.effect;
        let t = (e.life + e.jitter) / self.hz as f32;
        let speed = e.speed[0].abs().max(e.speed[1].abs());
        std::array::from_fn(|axis| {
            e.shape.extents[axis] * extent.abs()
                + speed * t
                + e.gravity[axis].abs() * (t * t * 0.5)
                + e.size[0].max(e.size[1]) * (1.0 + e.stretch * (speed + e.gravity[axis].abs() * t))
        })
    }
    /// 192 bytes, little endian words. See `layout.md` for every offset.
    pub fn payload(&self) -> [u8; 192] {
        let e = self.effect;
        let (cell, frames) = e.picture.unwrap_or((u32::MAX, 1));
        let mut w = [0u32; 48];
        w[..36].copy_from_slice(&[
            self.q,
            self.m,
            self.slots,
            self.period,
            self.hz,
            self.longest,
            e.count,
            e.shape.kind,
            e.shape.extents[0].to_bits(),
            e.shape.extents[1].to_bits(),
            e.shape.extents[2].to_bits(),
            e.life.to_bits(),
            e.jitter.to_bits(),
            e.speed[0].to_bits(),
            e.speed[1].to_bits(),
            e.spread.to_bits(),
            e.gravity[0].to_bits(),
            e.gravity[1].to_bits(),
            e.gravity[2].to_bits(),
            e.drag.to_bits(),
            e.size[0].to_bits(),
            e.size[1].to_bits(),
            e.size_curve as u32,
            u32::from_le_bytes(e.colour[0]),
            u32::from_le_bytes(e.colour[1]),
            e.colour_curve as u32,
            e.spin.to_bits(),
            e.stretch.to_bits(),
            cell,
            frames,
            u32::from(e.additive),
            u32::from(e.world),
            self.drawn_rate.to_bits(),
            0,
            0,
            0,
        ]);
        words(w)
    }
}
pub(crate) fn words<const N: usize, const B: usize>(words: [u32; N]) -> [u8; B] {
    let mut bytes = [0; B];
    for (to, word) in bytes.chunks_exact_mut(4).zip(words) {
        to.copy_from_slice(&word.to_le_bytes());
    }
    bytes
}
#[derive(Debug)]
pub struct Table {
    rows: Vec<(Named, Compiled)>,
    pub build: Build,
}
/// Game-wide history retention, independent of any effect's lifetime.
#[derive(Clone, Copy, Debug)]
pub struct Build {
    pub restore_depth: u16,
}
impl Default for Build {
    fn default() -> Self {
        Self { restore_depth: 16 }
    }
}
impl Table {
    /// Validates all content before any device resource is made. Atlas size is in cells.
    pub fn build(rows: &[Named], hz: u32, cells: u32) -> Result<Self, Refusal> {
        Self::build_with(rows, hz, cells, Build::default())
    }
    pub fn build_with(rows: &[Named], hz: u32, cells: u32, build: Build) -> Result<Self, Refusal> {
        let mut compiled = Vec::with_capacity(rows.len());
        for row in rows {
            let e = match row.definition {
                Definition::Particle(e) => e,
                Definition::Trail(t) => t.style,
            };
            let refuse = |code, field, fix| Refusal::new(code, row.name, field, fix);
            if hz == 0 {
                return Err(refuse("FX00", "hz", "use a positive tick rate"));
            }
            let Effect {
                count,
                rate,
                shape,
                life,
                jitter,
                speed,
                spread,
                gravity,
                drag,
                size,
                size_curve: _,
                colour: _,
                colour_curve: _,
                spin,
                stretch,
                picture,
                additive: _,
                world: _,
            } = e;
            for (field, value) in [
                ("rate", rate),
                ("life", life),
                ("jitter", jitter),
                ("speed", speed[0]),
                ("speed", speed[1]),
                ("spread", spread),
                ("drag", drag),
                ("size", size[0]),
                ("size", size[1]),
                ("spin", spin),
                ("stretch", stretch),
            ]
            .into_iter()
            .chain(shape.extents.map(|v| ("shape", v)))
            .chain(gravity.map(|v| ("gravity", v)))
            {
                if !value.is_finite() {
                    return Err(refuse("FX07", field, "use a finite value"));
                }
            }
            if life < 1.0 {
                return Err(refuse("FX02", "life", "use at least one tick"));
            }
            if jitter < 0.0 {
                return Err(refuse("FX03", "jitter", "use nonnegative jitter"));
            }
            if life + jitter > 3600.0 {
                return Err(refuse(
                    "FX04",
                    "life",
                    "keep life plus jitter at most 3600 ticks",
                ));
            }
            if drag < 0.0
                || stretch < 0.0
                || !(0.0..=std::f32::consts::PI).contains(&spread)
                || speed[0] > speed[1]
                || size.iter().chain(shape.extents.iter()).any(|v| *v < 0.0)
                || shape.kind > 3
            {
                return Err(refuse(
                    "FX09",
                    "shape/motion",
                    "use nonnegative dimensions and drag, ordered speed and spread in 0..pi",
                ));
            }
            if let Some((cell, frames)) = picture {
                if frames == 0 || cell >= cells || frames > cells - cell {
                    return Err(refuse("FX08", "picture", "use cells inside the atlas"));
                }
            }
            if let Definition::Trail(t) = row.definition {
                if !(2..=256).contains(&t.points) || !t.spacing.is_finite() || t.spacing <= 0.0 {
                    return Err(refuse(
                        "FX10",
                        "points/spacing",
                        "use 2..256 points and positive finite spacing",
                    ));
                }
            }
            let longest = ceil(life + jitter) as u32;
            let steps = ceil((life + jitter) * 256.0) as u32;
            let (mut q, mut m, mut slots, mut period) = (1, 1, count, steps);
            if count == 0 {
                let interval = 256.0 * hz as f32 / rate;
                if rate <= 0.0 || round(interval) < 1.0 {
                    return Err(refuse(
                        "FX01",
                        "rate",
                        "use a positive rate at most 512 births per tick",
                    ));
                }
                if interval >= 16777216.0 {
                    return Err(refuse(
                        "FX06",
                        "period",
                        "use a repeated burst or a shorter interval",
                    ));
                }
                let mut error = f32::MAX;
                for births in 1..=256 {
                    let steps = round(interval * births as f32) as u32;
                    if steps >= 1 << 24 {
                        break;
                    }
                    let difference =
                        (256.0 * hz as f32 * births as f32 / steps as f32 / rate - 1.0).abs();
                    if difference < error {
                        (q, m, error) = (steps, births, difference);
                    }
                    if error < 0.00001 {
                        break;
                    }
                }
                let groups = steps.div_ceil(q);
                slots = groups * m;
                period = groups * q;
            }
            if slots == 0 || slots > 16384 {
                return Err(refuse("FX05", "slots", "use at most 16384 live slots"));
            }
            if period >= 1 << 24 {
                return Err(refuse("FX06", "period", "keep the period below 2^24 steps"));
            }
            let result = Compiled {
                name: row.name,
                effect: e,
                hz,
                q,
                m,
                slots,
                period,
                longest,
                drawn_rate: if count == 0 {
                    256.0 * hz as f32 * m as f32 / q as f32
                } else {
                    0.0
                },
            };
            if result.reach(1.0).iter().any(|v| !v.is_finite()) {
                return Err(refuse(
                    "FX07",
                    "reach",
                    "reduce motion or dimensions to a finite reach",
                ));
            }
            compiled.push((*row, result));
        }
        Ok(Self {
            rows: compiled,
            build,
        })
    }
    /// Allocates a particle history using the game's declared restore depth.
    pub fn ring(&self, id: Id) -> Result<crate::Ring, Refusal> {
        Ok(crate::Ring::with_depth(
            self.effect(id)?.longest,
            self.build.restore_depth,
        ))
    }
    /// Allocates a trail history using the same game-wide restore depth.
    pub fn trail_points(&self, id: Id) -> Result<crate::TrailPoints, Refusal> {
        Ok(crate::TrailPoints::with_depth(
            *self.trail(id)?,
            self.build.restore_depth,
        ))
    }
    pub fn effect(&self, id: Id) -> Result<&Compiled, Refusal> {
        self.rows
            .get(id.0 as usize)
            .filter(|(r, _)| matches!(r.definition, Definition::Particle(_)))
            .map(|(_, e)| e)
            .ok_or_else(|| {
                Refusal::new(
                    "FX11",
                    "table",
                    "effect",
                    "use a particle handle from this table",
                )
            })
    }
    pub fn trail(&self, id: Id) -> Result<&TrailEffect, Refusal> {
        self.rows
            .get(id.0 as usize)
            .and_then(|(r, _)| match &r.definition {
                Definition::Trail(t) => Some(t),
                _ => None,
            })
            .ok_or_else(|| {
                Refusal::new(
                    "FX11",
                    "table",
                    "trail",
                    "use a trail handle from this table",
                )
            })
    }
}
