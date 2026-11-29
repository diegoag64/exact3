//! Saved row constants, including channels masked by a literal formula at these settings.
use exact_game_core::{
    authoring::{describe, LookRow},
    data::{decode, fnv1a},
};
use exact_game_plant_life::{tuning::*, Drawn};
use exact_game_post::ToneCurve;
use exact_game_scene_text::{check, look_part, BakedLooks, Desc};

fn row<T: LookRow + PartialEq + std::fmt::Debug>(
    part: &BakedLooks,
    key: &str,
    expected: T,
) -> Result<(), String> {
    let saved = part
        .rows
        .iter()
        .find(|r| r.row == fnv1a(T::NAME.as_bytes()) && r.spelling == key)
        .ok_or_else(|| format!("{}/{key} is absent", T::NAME))?;
    let actual: T = decode(&saved.bytes).unwrap();
    if actual != expected {
        return Err(format!(
            "{}/{key}: {actual:?} differs from {expected:?}",
            T::NAME
        ));
    }
    Ok(())
}

pub fn compare(text: &str) -> Result<(), String> {
    let description = describe::<Drawn, Tuning>().unwrap();
    let desc = Desc::read(&description.export()).unwrap();
    let files = vec![("picture.scene".into(), text.into())];
    let part = look_part(&desc, &check(&desc, &files))?;
    if part.rows.len() != 8 {
        return Err("compare every declared saved look row with its literal values".into());
    }
    for (key, sun_strength, fill_day, cloud_cover, fog_density) in [
        ("clear", 3.4, 0.7, 0.0, 0.004),
        ("rain", 1.36, 0.43, 0.6, 0.01),
        ("snow", 1.36, 0.43, 0.6, 0.01),
        ("storm", 0.85, 0.3625, 0.75, 0.0115),
    ] {
        row(
            &part,
            key,
            Daylight {
                sun_strength,
                sun_noon: [1.0, 1.0, 1.0],
                sun_horizon: [1.0, 0.85, 0.7],
                sun_shadows: true,
                fill_night: 0.25,
                fill_day,
                fill_colour: [0.75, 0.85, 1.0],
                fill_direction: [0.5, -0.6, -0.6],
                sky_zenith: [0.22, 0.38, 0.75],
                sky_horizon: [0.7, 0.76, 0.84],
                sky_ground: [0.3, 0.27, 0.2],
                sky_grey: [0.45, 0.6, 0.25],
                cloud_cover,
                sun_disc: 0.03,
                ambient: 1.0,
                fog_density,
                fog_falloff: 0.05,
                fog_base: 0.0,
            },
        )?;
    }
    row(
        &part,
        "night",
        Night {
            lantern_colour: [1., 0.625, 0.25],
            lantern_strength: 3.2,
            moon_strength: 0.25,
            moon_colour: [0.6, 0.7, 1.0],
            begins_below_horizon: -0.05,
        },
    )?;
    for (key, eye_height, eye_distance, look_height) in
        [("garden", 6.0, 7.5, 0.8), ("overview", 0.95, 0.75, 0.0)]
    {
        row(
            &part,
            key,
            Framing {
                eye_height,
                eye_distance,
                look_height,
                lens_angle: 0.9,
                near_plane: 0.1,
            },
        )?;
    }
    row(
        &part,
        "default",
        Tone {
            bloom: exact_game_post::Bloom {
                threshold: 0.9,
                intensity: 0.22,
                radius: 1.8,
            },
            curve: ToneCurve::Filmic,
            exposure: 0.0,
            contrast: 1.0,
            saturation: 1.0,
            lift: 0.0,
            gain: 1.0,
        },
    )
}
