//! Presentation values that a session installs from Plant Life's look text.

use exact_game_core::*;
use exact_game_post::ToneCurve;

/// Daylight, fill, sky and fog for one kind of weather.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Daylight {
    #[hint(0.0..=8.0, step = 0.01, group = "sun")]
    pub sun_strength: f32,
    #[hint(0.0..=1.0, step = 0.01, group = "sun", colour)]
    pub sun_noon: [f32; 3],
    #[hint(0.0..=1.0, step = 0.01, group = "sun", colour)]
    pub sun_horizon: [f32; 3],
    #[hint(group = "sun")]
    pub sun_shadows: bool,
    #[hint(0.0..=2.0, step = 0.01, group = "fill")]
    pub fill_night: f32,
    #[hint(0.0..=2.0, step = 0.0025, group = "fill")]
    pub fill_day: f32,
    #[hint(0.0..=1.0, step = 0.01, group = "fill", colour)]
    pub fill_colour: [f32; 3],
    #[hint(-1.0..=1.0, step = 0.05, group = "fill")]
    pub fill_direction: [f32; 3],
    #[hint(0.0..=1.0, step = 0.01, group = "sky", colour)]
    pub sky_zenith: [f32; 3],
    #[hint(0.0..=1.0, step = 0.01, group = "sky", colour)]
    pub sky_horizon: [f32; 3],
    #[hint(0.0..=1.0, step = 0.01, group = "sky", colour)]
    pub sky_ground: [f32; 3],
    #[hint(0.0..=1.0, step = 0.01, group = "sky")]
    pub sky_grey: [f32; 3],
    #[hint(0.0..=1.0, step = 0.01, group = "sky")]
    pub cloud_cover: f32,
    #[hint(0.0..=0.2, step = 0.001, group = "sky", angle)]
    pub sun_disc: f32,
    #[hint(0.0..=4.0, step = 0.05, group = "sky")]
    pub ambient: f32,
    #[hint(0.0..=0.05, step = 0.0005, group = "air")]
    pub fog_density: f32,
    #[hint(0.0..=0.2, step = 0.005, group = "air")]
    pub fog_falloff: f32,
    #[hint(-2.0..=2.0, step = 0.05, group = "air")]
    pub fog_base: f32,
}

/// Moonlight and the point below the horizon where it replaces sunlight.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Night {
    #[hint(0.0..=1.0, step = 0.025, group = "lantern", colour)]
    pub lantern_colour: [f32; 3],
    #[hint(0.0..=8.0, step = 0.1, group = "lantern")]
    pub lantern_strength: f32,
    #[hint(0.0..=2.0, step = 0.01, group = "moon")]
    pub moon_strength: f32,
    #[hint(0.0..=1.0, step = 0.01, group = "moon", colour)]
    pub moon_colour: [f32; 3],
    #[hint(-0.5..=0.5, step = 0.01, group = "moon")]
    pub begins_below_horizon: f32,
}

/// A camera framing: garden offsets in metres, overview offsets scaled by reach.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Framing {
    #[hint(0.0..=20.0, step = 0.05, group = "camera")]
    /// Metres in the garden; a multiplier of the garden's reach in the overview.
    pub eye_height: f32,
    #[hint(0.0..=20.0, step = 0.05, group = "camera")]
    /// Metres in the garden; a multiplier of the garden's reach in the overview.
    pub eye_distance: f32,
    #[hint(-2.0..=4.0, step = 0.1, group = "camera")]
    pub look_height: f32,
    #[hint(0.1..=2.0, step = 0.01, group = "lens", angle)]
    pub lens_angle: f32,
    #[hint(0.01..=2.0, step = 0.01, group = "lens")]
    pub near_plane: f32,
}

/// The view's tone curve and linear colour grade.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Tone {
    pub bloom: exact_game_post::Bloom,
    #[hint(group = "tone")]
    pub curve: ToneCurve,
    #[hint(-8.0..=8.0, step = 0.1, group = "grade")]
    pub exposure: f32,
    #[hint(0.0..=3.0, step = 0.05, group = "grade")]
    pub contrast: f32,
    #[hint(0.0..=3.0, step = 0.05, group = "grade")]
    pub saturation: f32,
    #[hint(-1.0..=1.0, step = 0.01, group = "grade")]
    pub lift: f32,
    #[hint(0.0..=3.0, step = 0.05, group = "grade")]
    pub gain: f32,
}

authored! { pub Tuning { params: [], tables: [], looks: [Daylight => &["clear", "rain", "snow", "storm"], Night => &["night"], Framing => &["garden", "overview"], Tone => &["default"]] } }

/// Completes the same description used by the build and the native session.
#[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
pub fn finalize(description: &mut authoring::Description) {
    exact_game_core::development! { description.commands::<crate::Development>(); }
    for (line, path) in crate::art::paths().into_iter().enumerate() {
        description.assets.push(authoring::Asset {
            name: path.into(),
            kind: 5,
            code: false,
            path: path.into(),
            facts: vec![],
            file: "src/art.rs".into(),
            line: line as u32 + 1,
        });
    }
}
