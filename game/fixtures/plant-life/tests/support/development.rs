use exact_game_core::*;
use exact_game_plant_life::*;

pub fn hash() -> u64 {
    let mut sim = Sim::new::<PlantLife>(Args::default(), SEED, IDENTITY).unwrap();
    for command in [
        Development::DevFill(64),
        Development::SetHour { hour: 18 },
        Development::SetWeather { sky: Sky::Storm },
        Development::GrowAll,
    ] {
        sim.input(development::event(sim.tick(), command)).unwrap();
        sim.step(1);
    }
    sim.hash()
}
