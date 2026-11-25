use exact_game_belfry::{Belfry, BelfryArgs, Climber};
use exact_game_clips::{ClipId, Mode};
use exact_game_core::{data::migrate, math::Vec2, *};

pub const EARLIER: Identity = Identity {
    logic: 0x62656c6672790001,
    content: 1,
};
/// The earlier representation of the same saved component.
#[derive(Clone, Copy, Data)]
#[data(name = "Climber")]
pub struct EarlierClimber {
    pub velocity: Vec2,
    pub facing: i8,
    pub grounded: bool,
    pub coyote: u8,
    pub hp: u8,
    pub invuln: u32,
    pub spark_cooldown: u16,
    pub aim: Vec2,
    pub trauma: f32,
}
impl EarlierClimber {
    pub fn current(self) -> Option<Climber> {
        let Self {
            velocity,
            facing,
            grounded,
            coyote,
            hp,
            invuln,
            spark_cooldown,
            aim,
            trauma,
        } = self;
        Some(Climber {
            velocity,
            facing,
            grounded,
            coyote,
            hp,
            invuln: invuln.try_into().ok()?,
            spark_cooldown,
            aim,
            trauma,
        })
    }
}
/// The saved run's complete state; changing the clip preserves its phase and direction.
#[derive(Clone, Copy, Data)]
#[data(name = "clips.Playing")]
pub struct EarlierPlaying {
    pub clip: ClipId,
    pub phase: u32,
    pub rate: i32,
    pub mode: Mode,
    pub back: bool,
    pub crossed: bool,
}
pub struct Continued;
impl Game for Continued {
    type Args = BelfryArgs;
    fn registration() -> Registration {
        Belfry::registration().continues(
            Identity::default(),
            EARLIER,
            vec![
                migrate::<EarlierClimber, Climber>(EarlierClimber::current),
                migrate::<EarlierPlaying, EarlierPlaying>(|mut p| {
                    if p.clip == ClipId::of("bell_ring") {
                        p.clip = ClipId::of("bell_sway");
                    }
                    Some(p)
                }),
            ],
        )
    }
    fn setup(w: &mut World, a: &BelfryArgs) {
        Belfry::setup(w, a);
    }
    fn tick(w: &mut World, i: &Input, a: &BelfryArgs) {
        Belfry::tick(w, i, a);
    }
    fn present(r: &Read, p: &mut Present, s: &Settings) {
        Belfry::present(r, p, s);
    }
    fn view(r: &Read, v: &mut ViewTick) {
        Belfry::view(r, v);
    }
}
