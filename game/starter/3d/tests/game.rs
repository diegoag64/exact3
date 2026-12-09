//! The game's hostless test: the first tick, a scenario from arguments to a pin,
//! mood cycling, a save loaded back, and the drive `game prove` runs natively and
//! as wasm32 (`examples/drive.rs`).
use exact_game_core::{Player, Read, Sim};
use exact_game_scenario::{
    Condition, ConditionValue, Expect, JournalRange, Pin, PlayerStart, Scenario, Start, Step,
    ViewStart,
};
use exact_game_starter_3d::{Args, Mood, Rover, SkyMood, TheGame, GLIDE, IDENTITY, SEED};

/// Arguments whose stride the explorer takes six ticks to cover.
const FAR: Args = Args {
    paused: false,
    stride: 48,
};

fn start(args: Args) -> Start {
    Start::new(&args, SEED, IDENTITY)
        .player(PlayerStart::new(
            Player(0),
            &["left", "right", "forward", "back", "mood"],
        ))
        .view(ViewStart::new(0, 960.0, 540.0, 1.0))
}

/// Whether one tick has run and took the explorer one glide to rest.
fn moved_in_one_tick(read: &Read) -> ConditionValue {
    let rover = read.query::<&Rover>().iter().next().map(|(_, r)| *r);
    let rover = rover.expect("the explorer");
    let tick = read.tick().0;
    let holds = tick == 1 && rover.x == -24 + GLIDE && rover.x == rover.target_x;
    let seen = format!("tick {tick}, x {}, target {}", rover.x, rover.target_x);
    ConditionValue::new(holds, seen)
}

/// The first tick: a press moves the explorer, and the explorer tells its host,
/// before a second tick runs.
pub fn first_tick(args: Args) -> Scenario {
    let moved = Condition::new("one tick took the explorer to rest", moved_in_one_tick);
    Scenario::new(
        "the first tick moves the explorer and tells its host",
        start(args),
    )
    .step(Step::press(Player(0), "right"))
    .expect(Expect::world(moved))
    .expect(Expect::message("arrived", 1, JournalRange::SinceLastStep))
}

/// Whether the explorer has come to rest away from its starting column.
fn at_rest(read: &Read) -> ConditionValue {
    let rover = read.query::<&Rover>().iter().next().map(|(_, r)| *r);
    let rover = rover.expect("the explorer");
    let rests = rover.x != -24 && rover.x == rover.target_x && rover.z == rover.target_z;
    ConditionValue::new(rests, format!("({}, {})", rover.x, rover.z))
}

/// A pin: the world's hash and the digest of what it emitted, at the tick the line
/// before it reached. `Pin::default()` records both in the report to paste here.
fn pin(world: u64, emitted: u64) -> Expect {
    Expect::pin(Pin {
        world: Some(world),
        emitted: Some(emitted),
        state: None,
    })
}

/// From arguments with a far stride: a press sends the explorer one stride to the
/// right; it glides there, comes to rest and tells the host once.
pub fn scenario() -> Scenario {
    Scenario::new("a press sends the explorer one stride", start(FAR))
        .step(Step::press(Player(0), "right"))
        .step(Step::wait(
            Condition::new("the explorer is at rest", at_rest),
            30,
        ))
        .expect(Expect::message("arrived", 1, JournalRange::SinceTicks(30)))
        .step(Step::save_load())
        .expect(pin(0x14a8_b7c7_837b_3ff9, 0xdb37_71db_f289_c6d0))
}

/// What `game prove` runs: fixed steps and pins, since a drive that runs on another
/// architecture cannot wait on a condition.
pub fn drive() -> Scenario {
    Scenario::new(
        "the explorer crosses the courtyard and cycles the lighting mood",
        start(FAR),
    )
    .step(Step::press(Player(0), "right"))
    .step(Step::advance(8))
    .expect(pin(0x7c16_5303_de59_a2b8, 0xdb37_71db_f289_c6d0))
    .step(Step::press(Player(0), "mood"))
    .step(Step::hold(Player(0), "forward", 4))
    .step(Step::advance(32))
    .expect(pin(0x7594_7075_117d_d4d0, 0x44cf_9b8f_2b1e_3269))
}

#[test]
fn the_first_tick_moves_the_explorer_and_tells_its_host() {
    assert_eq!(i32::from(Args::default().stride), GLIDE);
    first_tick(Args::default())
        .expect(pin(0xa201_e2ee_8655_8f8f, 0x531d_a834_8e39_248b))
        .run::<TheGame>()
        .assert();
}

/// The check is seen to fail: a stride of several glides moves the explorer in the
/// first tick and tells its host nothing until a later one.
#[test]
fn seeded_a_far_stride_tells_nothing_in_the_first_tick() {
    let report = first_tick(FAR).run::<TheGame>();
    assert!(!report.passed(), "an explorer still gliding passed");
}

#[test]
fn a_press_sends_the_explorer_one_stride() {
    scenario().run::<TheGame>().assert();
}

#[test]
fn the_drive_plays_to_its_pins() {
    drive().run::<TheGame>().assert();
}

#[test]
fn mood_action_cycles_all_four_lighting_presets() {
    let is_day = Condition::new("mood moved to Day", |read| {
        let mood = read.resource::<SkyMood>().mood;
        ConditionValue::new(mood == Mood::Day, format!("{mood:?}"))
    });
    let is_golden = Condition::new("mood wrapped back to GoldenHour", |read| {
        let mood = read.resource::<SkyMood>().mood;
        ConditionValue::new(mood == Mood::GoldenHour, format!("{mood:?}"))
    });
    Scenario::new(
        "cycling mood wraps through all four presets",
        start(Args::default()),
    )
    .step(Step::press(Player(0), "mood"))
    .expect(Expect::world(is_day))
    .expect(Expect::message("mood", 1, JournalRange::SinceLastStep))
    .step(Step::press(Player(0), "mood"))
    .step(Step::press(Player(0), "mood"))
    .step(Step::press(Player(0), "mood"))
    .expect(Expect::world(is_golden))
    .run::<TheGame>()
    .assert();
}

#[test]
fn a_save_loads_back_to_an_equal_hash() {
    let mut sim = Sim::new::<TheGame>(Args::default(), SEED, IDENTITY).unwrap();
    sim.step(30);
    let loaded = Sim::load::<TheGame>(&sim.save()).unwrap();
    assert_eq!(loaded.hash(), sim.hash());
}

/// The check is seen to fail: a pin one bit off is refused on its own line.
#[test]
fn seeded_moved_pin_is_refused() {
    let moved = scenario().expect(pin(0x14a8_b7c7_837b_3ff8, 0xdb37_71db_f289_c6d0));
    let report = moved.run::<TheGame>();
    assert!(!report.passed(), "a moved pin passed");
}

/// The check is seen to fail: an explorer that never tells its host is refused.
#[test]
fn seeded_missing_message_is_refused() {
    let silent = Scenario::new("no press, no arrival", start(Args::default()))
        .step(Step::advance(30))
        .expect(Expect::message("arrived", 1, JournalRange::SinceTicks(30)));
    assert!(
        !silent.run::<TheGame>().passed(),
        "an absent message passed"
    );
}
