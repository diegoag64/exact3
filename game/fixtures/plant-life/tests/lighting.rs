//! The literal picture is the reference for the saved look rows (LLP 1183.012 law 15).
#[path = "lighting/rows.rs"]
mod rows;
mod support;
#[path = "lighting/view.rs"]
mod view;

use exact_game_3d::{Environment, Fill, Fog, Sun};
use exact_game_core::{
    math::{sin_cos, Vec3},
    Settings, Sim,
};
use exact_game_plant_life::*;
use support::Garden;

fn day(now: u64) -> f32 {
    let day = balance::seconds(balance::DAY_S);
    ((now % day + day / 12) % day) as f32 / day as f32
}

// These expressions are the literal picture, with only the output collection changed.
fn literal(now: u64, sky: Sky) -> (Sun, Fill, Environment) {
    // A step of a 3,600th of a day: about every five ticks.
    let d = (day(now) * 3600.0).floor() / 3600.0;
    let (sin, cos) = sin_cos(d * core::f32::consts::TAU);
    let up = sin.max(0.0);
    let overcast = match sky {
        Sky::Clear => 1.0,
        Sky::Rain | Sky::Snow => 0.4,
        Sky::Storm => 0.25,
    };
    let daylight = (up * 4.0).min(1.0);
    let lightning = if sky == Sky::Storm {
        match (now / 4) % 75 {
            11 => 1.6,
            12 => 0.7,
            _ => 0.0,
        }
    } else {
        0.0
    };
    let towards_sun = Vec3::new(cos, sin, 0.35);
    let sun = if sin > -0.05 {
        Sun::new(
            -towards_sun,
            3.4 * daylight * overcast + 0.01 + lightning * 2.2,
        )
        .colour([1.0, 0.85 + 0.15 * daylight, 0.7 + 0.3 * daylight])
        .shadows(true)
    } else {
        Sun::new(Vec3::new(cos, sin, -0.35), 0.25 + lightning * 1.8)
            .colour([0.6, 0.7, 1.0])
            .shadows(true)
    };
    let fill = Fill {
        colour: [0.75, 0.85, 1.0],
        ..Fill::new(
            Vec3::new(0.5, -0.6, -0.6),
            0.25 + 0.45 * daylight * overcast + lightning * 0.4,
        )
    };
    let k = 0.04 + 0.86 * daylight * (0.5 + 0.5 * overcast) + lightning * 0.35;
    let grey = 1.0 - overcast;
    let blend = |clear: [f32; 3], cloud: f32| clear.map(|c| (c * (1.0 - grey) + cloud * grey) * k);
    let environment = Environment {
        zenith: blend([0.22, 0.38, 0.75], 0.45),
        horizon: blend([0.7, 0.76, 0.84], 0.6),
        ground: blend([0.3, 0.27, 0.2], 0.25),
        sun_disc: if sin > 0.0 { 0.03 } else { 0.0 },
        ambient: 1.0,
        fog: Fog {
            density: 0.004 + 0.01 * grey,
            falloff: 0.05,
            base: 0.0,
        },
    };
    (sun, fill, environment)
}

fn channels((sun, fill, sky): &(Sun, Fill, Environment)) -> Vec<(String, f32)> {
    let Sun {
        direction: sun_direction,
        colour: sun_colour,
        illuminance: sun_strength,
        shadows,
    } = sun;
    let Fill {
        direction: fill_direction,
        colour: fill_colour,
        illuminance: fill_strength,
    } = fill;
    let Environment {
        zenith,
        horizon,
        ground,
        sun_disc,
        ambient,
        fog: Fog {
            density,
            falloff,
            base,
        },
    } = sky;
    let mut values = Vec::new();
    for (name, vector) in [
        (
            "sun.direction",
            [sun_direction.x, sun_direction.y, sun_direction.z],
        ),
        ("sun.colour", *sun_colour),
        (
            "fill.direction",
            [fill_direction.x, fill_direction.y, fill_direction.z],
        ),
        ("fill.colour", *fill_colour),
        ("sky.zenith", *zenith),
        ("sky.horizon", *horizon),
        ("sky.ground", *ground),
    ] {
        values.extend(
            vector
                .into_iter()
                .enumerate()
                .map(|(i, v)| (format!("{name}[{i}]"), v)),
        );
    }
    values.extend(
        [
            ("sun.illuminance", *sun_strength),
            ("fill.illuminance", *fill_strength),
            ("sun.shadows", f32::from(*shadows)),
            ("sky.sun_disc", *sun_disc),
            ("sky.ambient", *ambient),
            ("fog.density", *density),
            ("fog.falloff", *falloff),
            ("fog.base", *base),
        ]
        .map(|(name, value)| (name.into(), value)),
    );
    values
}

fn distance(a: f32, b: f32) -> u32 {
    assert!(a.is_finite() && b.is_finite());
    a.to_bits().abs_diff(b.to_bits())
}

fn compare(
    actual: &(Sun, Fill, Environment),
    expected: &(Sun, Fill, Environment),
    bound: u32,
) -> Result<(u32, String), String> {
    let mut worst = (0, String::new());
    for ((name, a), (_, b)) in channels(actual).into_iter().zip(channels(expected)) {
        let ulps = distance(a, b);
        if ulps > worst.0 {
            worst = (ulps, format!("{name}: {a:?} versus {b:?}"));
        }
    }
    if worst.0 > bound {
        Err(format!("{} ULP, {}", worst.0, worst.1))
    } else {
        Ok(worst)
    }
}

#[test]
fn saved_picture_matches_literals_through_the_day() {
    rows::compare(include_str!("../looks/picture.scene")).unwrap();
    let mut g = Garden::of(Sim::new::<Drawn>(Args::default(), SEED, IDENTITY).unwrap());
    let day = balance::seconds(balance::DAY_S);
    let choice = g.edit(|w| w.spawn((drawn::Shown::DEFAULT,)));
    let mut worst = (0, String::new());
    let mut samples = 0;
    let pins = [0, 1, 15_001, 162_481, 7_211, 19_001, 40_051, 23_583];
    let hundredths = (0..=100).map(|i| (i * day / 100 + day - day / 12) % day);
    for now in hundredths.chain(pins).chain([17_150]) {
        for weather in [Sky::Clear, Sky::Rain, Sky::Snow, Sky::Storm] {
            g.edit(|w| {
                w.require_mut::<drawn::Shown>(choice).overview = false;
                w.resource_mut::<GardenClock>().away = now;
                w.resource_mut::<Weather>().sky = weather;
            });
            g.sim.present(&Settings::default());
            let actual = (
                g.sim.looks().instances::<Sun>().next().unwrap().1.clone(),
                g.sim.looks().instances::<Fill>().next().unwrap().1.clone(),
                g.sim
                    .looks()
                    .instances::<Environment>()
                    .next()
                    .unwrap()
                    .1
                    .clone(),
            );
            let bound = if pins.contains(&now) { 0 } else { 1 };
            let reading = compare(&actual, &literal(now, weather), bound)
                .unwrap_or_else(|error| panic!("time {now}, {weather:?}: {error}"));
            if reading.0 > worst.0 {
                worst = (reading.0, format!("time {now}, {weather:?}, {}", reading.1));
            }
            for overview in [false, true] {
                g.edit(|w| w.require_mut::<drawn::Shown>(choice).overview = overview);
                view::compare(&mut g).unwrap_or_else(|error| {
                    panic!("time {now}, {weather:?}, overview {overview}: {error}")
                });
            }
            samples += 1;
        }
    }
    println!(
        "{samples} pictures, {} channels each, both views bit for bit; largest difference {} ULP at {}",
        channels(&literal(0, Sky::Clear)).len(),
        worst.0,
        worst.1
    );
}

#[test]
#[cfg(debug_assertions)]
fn seeded_saved_values_hidden_by_a_frame_or_formula_are_refused() {
    let original = include_str!("../looks/picture.scene");
    for (from, to, refused) in [
        ("sun_strength: 3.4", "sun_strength: 5", "Daylight/clear"),
        (
            "sky_grey: [0.45, 0.6, 0.25]",
            "sky_grey: [0.46, 0.6, 0.25]",
            "Daylight/clear",
        ),
        (
            "begins_below_horizon: -0.05",
            "begins_below_horizon: -0.05001",
            "Night/night",
        ),
    ] {
        let changed = original.replacen(from, to, 1);
        let error = rows::compare(&changed).unwrap_err();
        assert!(error.contains(refused), "{error}");
        println!("refused saved {from}: {refused}");
    }
}

#[test]
#[cfg(debug_assertions)]
fn seeded_channel_two_ulps_away_is_refused() {
    let expected = literal(0, Sky::Clear);
    for (green, bound, refused) in [("0.9999999", 1, "2 ULP"), ("0.99999994", 0, "1 ULP")] {
        let text = include_str!("../looks/picture.scene").replace(
            "sun_noon: [1.0, 1.0, 1.0]",
            &format!("sun_noon: [1.0, {green}, 1.0]"),
        );
        let mut g = Garden::of(Sim::new::<Drawn>(Args::default(), SEED, IDENTITY).unwrap());
        g.sim
            .lend_look_rows(std::rc::Rc::new(support::look_rows_from(&text)));
        g.sim.present(&Settings::default());
        let actual = (
            g.sim.looks().instances::<Sun>().next().unwrap().1.clone(),
            g.sim.looks().instances::<Fill>().next().unwrap().1.clone(),
            g.sim
                .looks()
                .instances::<Environment>()
                .next()
                .unwrap()
                .1
                .clone(),
        );
        assert!(compare(&actual, &expected, bound)
            .unwrap_err()
            .contains(refused));
    }
}

#[test]
#[cfg(debug_assertions)]
fn seeded_view_values_are_refused_through_the_reader() {
    let text = include_str!("../looks/picture.scene");
    let garden = text
        .lines()
        .find(|line| line.starts_with("  garden {"))
        .unwrap()
        .split_once('{')
        .unwrap()
        .1;
    let overview = text
        .lines()
        .find(|line| line.starts_with("  overview {"))
        .unwrap();
    for (name, changed, overview, refused) in [
        (
            "framing distance",
            text.replace("eye_distance: 7.5", "eye_distance: 7.6"),
            false,
            "camera.pose",
        ),
        (
            "grade saturation",
            text.replace("saturation: 1.0", "saturation: 0.9"),
            false,
            "grade",
        ),
        (
            "overview reads garden",
            text.replace(overview, &format!("  overview {{{garden}")),
            true,
            "camera.pose",
        ),
    ] {
        let mut g = Garden::of(Sim::new::<Drawn>(Args::default(), SEED, IDENTITY).unwrap());
        g.sim
            .lend_look_rows(std::rc::Rc::new(support::look_rows_from(&changed)));
        g.edit(|w| {
            w.spawn((drawn::Shown {
                overview,
                ..drawn::Shown::DEFAULT
            },))
        });
        let error = view::compare(&mut g).unwrap_err();
        assert!(error.contains(refused), "{name}: {error}");
        println!("refused {name}: {error}");
    }
}

#[cfg(debug_assertions)]
fn tuning_scopes(seed: bool) {
    let mut g = Garden::of(Sim::new::<Drawn>(Args::default(), SEED, IDENTITY).unwrap());
    g.sim.present(&Settings::default());
    let text = include_str!("../looks/picture.scene").replacen(
        "sun_strength: 3.4",
        "sun_strength: 7.0",
        1,
    );
    g.sim
        .lend_look_rows(std::rc::Rc::new(support::look_rows_from(&text)));
    if seed {
        g.sim.inject(exact_game_core::Fault::RerunEveryScope);
    }
    let changed = g.sim.present(&Settings::default());
    assert_eq!(
        changed.scopes_rerun, 1,
        "one dependency-tracked scope reran"
    );
    assert_eq!(changed.scopes_always, 0);
    g.sim
        .lend_look_rows(std::rc::Rc::new(support::look_rows_from(&text)));
    let equal = g.sim.present(&Settings::default());
    assert_eq!(equal.scopes_rerun + equal.scopes_always, 0);
    println!(
        "Plant Life scopes: sun_strength={} equal=0",
        changed.scopes_rerun
    );
}

#[test]
#[cfg(debug_assertions)]
fn installing_daylight_reruns_one_scope_and_equal_rows_rerun_nothing() {
    tuning_scopes(false);
}

#[test]
#[cfg(debug_assertions)]
fn seeded_all_scopes_on_a_tuning_edit_is_refused() {
    let failure = std::panic::catch_unwind(|| tuning_scopes(true)).unwrap_err();
    let message = failure.downcast_ref::<String>().unwrap();
    assert!(
        message.contains("one dependency-tracked scope reran"),
        "{message}"
    );
}

#[test]
fn daylight_dusk_and_storm_light_the_glass_and_ripe_gold() {
    use exact_game_3d::ModelLook;
    let mut g = Garden::of(Sim::new::<Drawn>(Args::default(), SEED, IDENTITY).unwrap());
    g.edit(|w| {
        let plant = garden::plant(w, 0, [0, 0], 0);
        w.require_mut::<Plant>(plant).stage = 3;
        let due = w.require::<Plant>(plant).next_stage();
        garden::grow(w, Seeded::None, plant, due);
        let fruit = w.require::<Plant>(plant).fruits[0].unwrap();
        let due = w.require::<Fruit>(fruit).ripe_at;
        garden::ripen_due(w, Seeded::None, fruit, due);
        w.require_mut::<Fruit>(fruit).muts = balance::GOLD;
    });
    for (now, weather, gate) in [
        (0, Sky::Clear, 0.),
        (7211, Sky::Clear, 0.5),
        (15001, Sky::Clear, 1.),
        (0, Sky::Storm, 1.),
    ] {
        g.edit(|w| {
            w.resource_mut::<GardenClock>().away = now;
            w.resource_mut::<Weather>().sky = weather;
        });
        g.sim.rebuild_derived();
        g.sim.present(&Settings::default());
        let glass = {
            let look = g
                .sim
                .looks()
                .instances::<ModelLook>()
                .find(|(_, l)| l.model == art::LANTERN)
                .unwrap()
                .1;
            assert_eq!(look.material, 0);
            look.emissive.unwrap_or([0.; 3])
        };
        assert_eq!(glass, [3.2, 2., 0.8].map(|c| c * gate), "{now} {weather:?}");
        let fruit_entity = g.r().query::<&Fruit>().iter().next().unwrap().0;
        let fruit_look = g.sim.looks().get::<ModelLook>(fruit_entity).unwrap();
        assert_eq!(fruit_look.material, 0);
        let gold = fruit_look.emissive.unwrap_or([0.; 3])[0];
        assert!((gold - (0.077 + (1.4 - 0.077) * gate)).abs() < 0.001);
    }
}

#[cfg(debug_assertions)]
mod lantern_work {
    use super::*;
    use exact_game_core::{Game, Input, Present, Read, Registration, World};

    struct Fenced<const EVERY_TICK: bool>;
    impl<const EVERY_TICK: bool> Game for Fenced<EVERY_TICK> {
        type Args = Args;
        fn registration() -> Registration {
            Drawn::registration()
        }
        fn setup(w: &mut World, args: &Args) {
            Drawn::setup(w, args);
            w.insert_resource(Schedule::default());
        }
        fn tick(w: &mut World, input: &Input, args: &Args) {
            Drawn::tick(w, input, args);
        }
        fn present(read: &Read, out: &mut Present, _: &Settings) {
            if EVERY_TICK {
                read.tick();
            }
            picture::scenery(read, out);
        }
    }

    fn count<const EVERY_TICK: bool>(size: u16, ticks: u64) -> (u64, usize) {
        let mut g =
            Garden::of(Sim::new::<Fenced<EVERY_TICK>>(Args::default(), SEED, IDENTITY).unwrap());
        g.edit(|w| w.resource_mut::<Plots>().size = size);
        g.sim.rebuild_derived();
        let settings = Settings::default();
        let mut runs = g.sim.present(&settings).scopes_rerun;
        let lanterns = g
            .sim
            .looks()
            .instances::<exact_game_3d::ModelLook>()
            .filter(|(_, l)| l.model == art::LANTERN)
            .count();
        for _ in 0..ticks {
            g.sim.step(1);
            runs += g.sim.present(&settings).scopes_rerun;
            if runs > 9 {
                break;
            }
        }
        (runs, lanterns)
    }

    #[test]
    fn steady_daylight_keeps_the_lanterns() {
        assert_eq!(count::<false>(6, 32), (1, 8));
        assert!(count::<true>(6, 32).0 > 9);
    }

    #[test]
    fn a_day_has_at_most_nine_lantern_presentations() {
        let day = balance::seconds(balance::DAY_S);
        for (size, lanterns) in [(6, 8), (48, 48)] {
            let got = count::<false>(size, day);
            println!(
                "{size} plots per side, {} lanterns, {} scope runs",
                got.1, got.0
            );
            assert_eq!(got, (9, lanterns));
            assert!(count::<true>(size, day).0 > 9);
        }
    }
}
