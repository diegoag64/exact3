//! Exercises the same message at the live, saved and capsule admission doors.
//! The topic arrives at run time so the delivery's bytes can be scanned independently.
use exact_game_core::*;
use exact_game_plant_life::{Args, PlantLife, IDENTITY, SEED};

fn main() {
    let args: Vec<_> = std::env::args().collect();
    assert_eq!(args.len(), 3, "pass delivery or development and a topic");
    let delivery = args[1] == "delivery";
    let event = InputEvent {
        at: Tick(0),
        player: Player(0),
        kind: InputKind::Message(Inbound {
            topic: args[2].clone(),
            payload: [0u32.to_le_bytes(), 4u32.to_le_bytes()].concat(),
        }),
    };
    let mut sim = Sim::new::<PlantLife>(Args::default(), SEED, IDENTITY).unwrap();
    let before = sim.save();
    let answer = sim.input(event.clone());
    if delivery {
        assert!(matches!(answer, Err(Refused::Content(e)) if e.data.code == "E0760"));
        assert_eq!(sim.save(), before);
    } else {
        answer.unwrap();
        let mut loaded = Sim::load::<PlantLife>(&sim.save()).unwrap();
        sim.step(1);
        loaded.step(1);
        assert_eq!(loaded.hash(), sim.hash());
        assert_eq!(
            sim.world()
                .resource::<exact_game_plant_life::Census>()
                .plants,
            4
        );
    }
    let code = if delivery { "E0760" } else { "E0761" };
    assert_eq!(
        development::capsule_input(&event).unwrap_err().data.code,
        code
    );
    let mut sim = Sim::new::<PlantLife>(Args::default(), SEED, IDENTITY).unwrap();
    let mut ordinary = event;
    let InputKind::Message(message) = &mut ordinary.kind else {
        unreachable!()
    };
    message.topic.replace_range(..1, "?");
    let placeholder = message.topic.clone();
    sim.input(ordinary.clone()).unwrap();
    let mut save = sim.save();
    let at = save
        .windows(placeholder.len())
        .position(|b| b == placeholder.as_bytes())
        .unwrap();
    save[at..at + placeholder.len()].copy_from_slice(args[2].as_bytes());
    if delivery {
        assert!(
            matches!(Sim::load::<PlantLife>(&save), Err(LoadError::Content(e)) if e.data.code == "E0760")
        );
        assert!(
            matches!(Sim::inspect(&save), Err(LoadError::Content(e)) if e.data.code == "E0760")
        );
    } else {
        Sim::load::<PlantLife>(&save).unwrap();
    }
    let mut recording = Sim::new::<PlantLife>(Args::default(), SEED, IDENTITY).unwrap();
    let mut recorder = exact_game_replay::Recorder::start(&recording, 1).unwrap();
    recording.input(ordinary).unwrap();
    recording.step(1);
    recorder.observe(&recording).unwrap();
    let mut capsule = recorder.finish().unwrap().encode();
    let at = capsule
        .windows(placeholder.len())
        .position(|b| b == placeholder.as_bytes())
        .unwrap();
    capsule[at..at + placeholder.len()].copy_from_slice(args[2].as_bytes());
    let end = capsule.len();
    let mut digest = data::Hasher::new();
    digest.bytes(&capsule[..end - 15]);
    capsule[end - 8..].copy_from_slice(&digest.finish().to_le_bytes());
    assert_eq!(
        exact_game_replay::Capsule::decode(&capsule)
            .unwrap_err()
            .code(),
        code
    );
    println!("live, pending save and capsule: {}", args[1]);
}
