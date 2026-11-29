#![cfg(any(debug_assertions, exact_game_development))]

use exact_game_core::*;
use exact_game_plant_life::*;

#[test]
fn commands_reach_dusk_storm_and_a_full_grown_garden_and_replay() {
    let mut sim = Sim::new::<PlantLife>(Args::default(), SEED, IDENTITY).unwrap();
    sim.hold_confirmation();
    let checkpoint = sim.checkpoint();
    let run = |sim: &mut Sim| {
        for command in [
            Development::SetHour { hour: 18 },
            Development::SetWeather { sky: Sky::Storm },
            Development::GrowAll,
        ] {
            sim.input(development::event(sim.tick(), command)).unwrap();
            sim.step(1);
        }
        let w = sim.world();
        let day = balance::seconds(balance::DAY_S);
        let now = w.tick().0 + w.resource::<GardenClock>().away;
        let hour = ((now % day + day / 3) % day) * 24 / day;
        assert_eq!(hour, 18);
        assert_eq!(w.resource::<Weather>().sky, Sky::Storm);
        assert!(w.resource::<Plots>().full());
        w.query::<&Plant>()
            .for_each(|p| assert_eq!(p.stage, garden::MATURE));
        w.query::<&Fruit>().for_each(|f| assert!(f.ripe));
        sim.hash()
    };
    let hash = run(&mut sim);
    sim.restore(&checkpoint).unwrap();
    assert_eq!(run(&mut sim), hash);
}

#[test]
fn late_input_replays_the_garden_command_across_each_later_tick() {
    use exact_game_replay::{Frame, Rollback};
    let command = || development::event(Tick(2), Development::DevFill(4));
    let late = || Frame::Messages {
        tick: Tick(1),
        ordinal: 1,
        events: vec![InputEvent {
            at: Tick(1),
            player: Player(0),
            kind: InputKind::Message(Inbound {
                topic: COMMAND.into(),
                payload: data::encode(&Command::Buy(0)),
            }),
        }],
    };
    for pending in 0..3 {
        let start = || {
            let mut sim = Sim::new::<PlantLife>(Args::default(), SEED, IDENTITY).unwrap();
            if pending != 0 {
                sim.input(command()).unwrap();
                if pending == 1 {
                    sim.hold_confirmation();
                    let checkpoint = sim.checkpoint();
                    sim.step(1);
                    sim.restore(&checkpoint).unwrap();
                } else {
                    sim = Sim::load::<PlantLife>(&sim.save()).unwrap();
                }
            }
            sim
        };
        for arrival in 3..8 {
            let mut reference = Rollback::new(start());
            let mut delayed = Rollback::new(start());
            for at in 0..9 {
                let commands = if at == 2 && pending == 0 {
                    vec![Frame::Messages {
                        tick: Tick(at),
                        ordinal: at,
                        events: vec![command()],
                    }]
                } else {
                    vec![]
                };
                let mut on_time = commands.clone();
                if at == 1 {
                    on_time.push(late());
                }
                reference.advance(on_time).unwrap();
                delayed.advance(commands).unwrap();
                if at + 1 == arrival {
                    assert_eq!(
                        delayed.receive(late()).unwrap().resimulated_ticks,
                        arrival - 1
                    );
                }
                if at + 1 >= arrival {
                    assert_eq!(
                        delayed.sim().hash(),
                        reference.sim().hash(),
                        "pending={pending}, arrival={arrival}, tick={at}"
                    );
                    assert_eq!(delayed.sim().world().resource::<Census>().plants, 4);
                }
            }
        }
    }
}
