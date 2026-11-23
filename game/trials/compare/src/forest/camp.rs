//! The day and night cycle, the sky, and the campfire whose light is the safe zone
//! (exact2's `camp.rs`). exact2's tick writes its lights, its sky and an emitter's
//! rate as saved state; so does this port, as plain saved components and a
//! resource, so the two ticks write the same rows.

use super::kit::Emitter;
use super::Named;
use crate::geom::{at, looking_at, normalize, rotation_x, rotation_y};
use exact_game_core::math::{sin_cos, Pose, Vec3};
use exact_game_core::{Data, Transform, World};

/// Seconds of daylight, dusk included.
pub const DAY: f32 = 80.0;
/// Seconds of night.
pub const NIGHT: f32 = 50.0;
pub const PERIOD: f32 = DAY + NIGHT;
const DUSK: f32 = 10.0;
const DAWN: f32 = 8.0;
pub const MAX_FUEL: f32 = 100.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Cycle {
    /// The current day, from 1.
    pub day: u32,
    /// Seconds into the current day and night.
    pub t: f32,
    /// Nights survived.
    pub survived: u32,
}

impl Cycle {
    pub fn night(&self) -> bool {
        self.t >= DAY
    }

    /// 0 in full daylight, 1 in full night.
    pub fn darkness(&self) -> f32 {
        use super::grove::smoothstep;
        if self.t < DAWN {
            1.0 - smoothstep(0.0, DAWN, self.t)
        } else if self.t < DAY - DUSK {
            0.0
        } else if self.t < DAY {
            smoothstep(DAY - DUSK, DAY, self.t)
        } else {
            1.0
        }
    }

    pub fn phase(&self) -> &'static str {
        if self.night() {
            "Night"
        } else if self.t >= DAY - DUSK {
            "Dusk"
        } else if self.t < DAWN && self.day > 1 {
            "Dawn"
        } else {
            "Day"
        }
    }

    /// Seconds until the next change between day and night.
    pub fn left(&self) -> f32 {
        match self.night() {
            true => PERIOD - self.t,
            false => DAY - self.t,
        }
    }
}

/// Fuel in the fire; the safe radius grows with it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Fire {
    pub fuel: f32,
    pub fed: u32,
}

impl Fire {
    pub fn radius(&self) -> f32 {
        match self.fuel <= 0.0 {
            true => 0.0,
            false => 4.0 + self.fuel * 0.2,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Fog {
    pub color: [f32; 3],
    pub density: f32,
    pub height_falloff: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Bloom {
    pub threshold: f32,
    pub intensity: f32,
    pub radius: f32,
}

/// The sky: what exact2's `Environment` holds that the forest writes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Environment {
    pub zenith: [f32; 3],
    pub horizon: [f32; 3],
    pub ground: [f32; 3],
    pub ambient: f32,
    pub fog: Fog,
    pub bloom: Bloom,
}

#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct DirectionalLight {
    pub color: [f32; 3],
    pub illuminance: f32,
    pub shadows: bool,
}

impl Default for DirectionalLight {
    fn default() -> Self {
        DirectionalLight {
            color: [1.0; 3],
            illuminance: 10000.0,
            shadows: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct PointLight {
    pub color: [f32; 3],
    pub intensity: f32,
    pub range: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct SpotLight {
    pub color: [f32; 3],
    pub intensity: f32,
    pub range: f32,
    pub inner: f32,
    pub outer: f32,
}

const DAY_SKY: ([f32; 3], [f32; 3], [f32; 3]) =
    ([0.22, 0.42, 0.78], [0.58, 0.68, 0.72], [0.05, 0.06, 0.03]);
const NIGHT_SKY: ([f32; 3], [f32; 3], [f32; 3]) = (
    [0.004, 0.006, 0.018],
    [0.01, 0.014, 0.03],
    [0.002, 0.002, 0.003],
);

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        lerp(a[0], b[0], t),
        lerp(a[1], b[1], t),
        lerp(a[2], b[2], t),
    ]
}

pub fn environment(dark: f32) -> Environment {
    Environment {
        zenith: mix3(DAY_SKY.0, NIGHT_SKY.0, dark),
        horizon: mix3(DAY_SKY.1, NIGHT_SKY.1, dark),
        ground: mix3(DAY_SKY.2, NIGHT_SKY.2, dark),
        ambient: lerp(0.6, 0.35, dark),
        fog: Fog {
            color: mix3([0.5, 0.6, 0.62], [0.004, 0.006, 0.012], dark),
            density: lerp(0.007, 0.03, dark),
            height_falloff: 0.04,
        },
        bloom: Bloom {
            threshold: 1.0,
            intensity: lerp(0.12, 0.3, dark),
            radius: 1.5,
        },
    }
}

/// The cycle, the fire, the sky, the sun and the moon, the fire's light and flame,
/// its embers, and the logs and stones around it.
pub fn build(w: &mut World, named: &mut Named) {
    w.insert_resource(Cycle {
        day: 1,
        t: DAWN,
        survived: 0,
    });
    w.insert_resource(Fire { fuel: 60.0, fed: 0 });
    w.insert_resource(environment(0.0));
    let aimed = |x, y, z| Transform(looking_at(at(x, y, z), Vec3::ZERO, Vec3::Y));
    named.sun = w.spawn((aimed(30.0, 60.0, 20.0), DirectionalLight::default()));
    let moon = DirectionalLight {
        color: [0.55, 0.65, 1.0],
        illuminance: 0.0,
        shadows: false,
    };
    named.moon = w.spawn((aimed(-21.0, 51.0, -24.0), moon));
    let light = PointLight {
        color: [1.0, 0.55, 0.2],
        intensity: 0.0,
        range: 1.0,
    };
    named.fire = w.spawn((Transform(at(0.0, 3.0, 0.0)), light));
    named.flame = w.spawn(Transform(at(0.0, 0.45, 0.0)));
    let embers = Emitter::sparks(40.0, 1.6, 9);
    named.embers = w.spawn((Transform(at(0.0, 0.6, 0.0)), embers));
    for k in 0..6 {
        let a = k as f32 / 6.0 * std::f32::consts::TAU;
        let (s, c) = sin_cos(a);
        w.spawn(Transform(Pose {
            translation: Vec3::new(c * 0.55, 0.15, s * 0.55),
            rotation: rotation_y(-a) * rotation_x(1.3),
            scale: Vec3::ONE,
        }));
    }
    for k in 0..10 {
        let a = k as f32 / 10.0 * std::f32::consts::TAU;
        let (s, c) = sin_cos(a);
        w.spawn(Transform(at(c * 1.25, 0.1, s * 1.25)));
    }
}

/// Advances the clock, burns fuel, and sets the sky and the fire. True on the tick
/// a night is survived.
pub fn step(w: &mut World, n: &Named, player: Vec3) -> bool {
    let dt = w.dt();
    let (dawned, dark, night) = {
        let mut c = w.resource_mut::<Cycle>();
        c.t += dt;
        let mut dawned = false;
        if c.t >= PERIOD {
            c.t -= PERIOD;
            c.day += 1;
            c.survived += 1;
            dawned = true;
        }
        (dawned, c.darkness(), c.night())
    };
    let radius = {
        let mut f = w.resource_mut::<Fire>();
        f.fuel = (f.fuel - dt * if night { 0.6 } else { 0.4 }).max(0.0);
        f.radius()
    };
    // The sky changes only at dusk and dawn; an equal write would still mark it.
    let env = environment(dark);
    if *w.resource::<Environment>() != env {
        *w.resource_mut::<Environment>() = env;
    }
    let t = w.resource::<Cycle>().t;
    let sun_angle = (t / DAY).clamp(0.0, 1.0) * std::f32::consts::PI;
    let (s, c) = sin_cos(sun_angle);
    let sun = normalize(Vec3::new(c * 0.8, s.max(0.08) * 1.2, 0.35));
    let from = at(
        player.x + sun.x * 60.0,
        sun.y * 60.0,
        player.z + sun.z * 60.0,
    );
    let aim = Vec3::new(player.x, 0.0, player.z);
    *w.require_mut::<Transform>(n.sun) = Transform(looking_at(from, aim, Vec3::Y));
    {
        // The sun fades at dusk; its shadows stop once it lights nothing.
        let mut light = w.require_mut::<DirectionalLight>(n.sun);
        let next = 9000.0 * (0.35 + 0.65 * s.max(0.0)) * (1.0 - dark);
        let shadows = dark < 0.95;
        if light.illuminance != next || light.shadows != shadows {
            light.illuminance = next;
            light.shadows = shadows;
        }
    }
    {
        let mut moon = w.require_mut::<DirectionalLight>(n.moon);
        let next = 900.0 * dark;
        if moon.illuminance != next {
            moon.illuminance = next;
        }
    }
    // The fire's light follows its fuel; its intensity keeps the edge equally lit.
    {
        let mut light = w.require_mut::<PointLight>(n.fire);
        light.range = radius * 1.7 + 0.01;
        light.intensity = match radius > 0.0 {
            true => 3000.0 * radius * radius,
            false => 0.0,
        };
    }
    let flame = 0.25 + radius / 24.0 * 0.9;
    w.require_mut::<Transform>(n.flame).0.scale = Vec3::splat(flame);
    w.require_mut::<Emitter>(n.embers).rate = radius * 3.0;
    dawned
}
