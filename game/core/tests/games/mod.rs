//! The games the acceptance checks run beside the fixture: the fixture with a
//! capability, with a scope that hides a read, a bell that rings on input, and one
//! component at four versions of its schema.
#![allow(dead_code)]

use exact_game_core::math::Vec2;
use exact_game_core::*;
use exact_game_drift::{Args, Body, Drift, Drifter, Tint, Wind, CROSSED};

pub type Check = Result<(), String>;

pub fn text<E: std::fmt::Display>(error: E) -> String {
    error.to_string()
}

/// The test double of a capability: one integer kept outside the world's pages.
#[derive(Default)]
pub struct Double {
    pub count: u64,
}

impl Capability for Double {
    fn name(&self) -> &'static str {
        "double"
    }
    fn checkpoint(&self) -> Box<dyn std::any::Any> {
        Box::new(self.count)
    }
    fn restore(&mut self, checkpoint: &dyn std::any::Any) {
        self.count = *checkpoint
            .downcast_ref()
            .expect("this capability's checkpoint");
    }
    fn save(&self, w: &mut data::Writer) {
        w.u64(self.count);
    }
    fn load(&mut self, r: &mut data::Reader) -> Result<(), data::DecodeError> {
        self.count = r.u64()?;
        Ok(())
    }
    fn checkpoint_cost(&self) -> Cost {
        Cost::Bytes(8)
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

/// The fixture with the double registered: each tick counts in it.
pub struct Counted;

impl Game for Counted {
    type Args = Args;
    fn registration() -> Registration {
        Drift::registration().capability(None, |_| Box::new(Double::default()))
    }
    fn setup(w: &mut World, args: &Args) {
        Drift::setup(w, args);
    }
    fn tick(w: &mut World, input: &Input, args: &Args) {
        Drift::tick(w, input, args);
        w.capability_mut::<Double>().count += 1;
    }
}

/// A capability that keeps nothing and hands its key to the test, which reads
/// marks with it inside an edit, as a capability's step does.
pub struct Door(pub engine::EngineKey);

impl Door {
    pub fn made(key: engine::EngineKey) -> Box<dyn Capability> {
        Box::new(Door(key))
    }
}

impl Capability for Door {
    fn name(&self) -> &'static str {
        "door"
    }
    fn checkpoint(&self) -> Box<dyn std::any::Any> {
        Box::new(())
    }
    fn restore(&mut self, _: &dyn std::any::Any) {}
    fn save(&self, _: &mut data::Writer) {}
    fn load(&mut self, _: &mut data::Reader) -> Result<(), data::DecodeError> {
        Ok(())
    }
    fn checkpoint_cost(&self) -> Cost {
        Cost::Pages
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

/// The fixture with a door.
pub struct Opened;

impl Game for Opened {
    type Args = Args;
    fn registration() -> Registration {
        Drift::registration().capability(None, Door::made)
    }
    fn setup(w: &mut World, args: &Args) {
        Drift::setup(w, args);
    }
    fn tick(w: &mut World, input: &Input, args: &Args) {
        Drift::tick(w, input, args);
    }
}

/// The fixture with a scope that reads the wind without declaring it.
pub struct Leaky;

impl Game for Leaky {
    type Args = Args;
    fn registration() -> Registration {
        Drift::registration()
    }
    fn setup(w: &mut World, args: &Args) {
        Drift::setup(w, args);
    }
    fn tick(w: &mut World, input: &Input, args: &Args) {
        Drift::tick(w, input, args);
    }
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Drifter>(w, |_, _, out| {
            out.look(Tint([w.resource::<Wind>().gusts as f32, 0.0, 0.0]));
        });
    }
}

/// The fixture in pages of 64 rows.
pub struct Narrow;

impl Game for Narrow {
    type Args = Args;
    fn registration() -> Registration {
        Drift::registration().page_rows(64)
    }
    fn setup(w: &mut World, args: &Args) {
        Drift::setup(w, args);
    }
    fn tick(w: &mut World, input: &Input, args: &Args) {
        Drift::tick(w, input, args);
    }
}

/// A simulation of `G` with the fixture's pinned seed and script queued.
pub fn started<G: Game<Args = Args>>(args: Args) -> Sim {
    let mut sim = Sim::new::<G>(args, exact_game_drift::SEED, Identity::default()).unwrap();
    for event in exact_game_drift::script() {
        sim.input(event).unwrap();
    }
    sim
}

pub mod mislisted {
    use exact_game_core::{components, Data};

    /// A look listed as saved state, which is the mistake the boundary refuses.
    #[derive(Clone, Copy, PartialEq, Data)]
    pub struct Flash {
        pub level: f32,
    }

    components! { saved: [Flash] }
}

/// A game that rings when asked: a message and a cue for each player's press.
pub struct Bell;

impl Game for Bell {
    type Args = ();
    fn registration() -> Registration {
        Drift::registration()
    }
    fn setup(w: &mut World, _: &()) {
        w.insert_resource(Wind {
            push: Vec2::ZERO,
            gusts: 0,
        });
        for _ in 0..2 {
            w.spawn(Body {
                position: Vec2::ZERO,
                velocity: Vec2::ZERO,
            });
        }
    }
    fn tick(w: &mut World, input: &Input, _: &()) {
        for (entity, _) in w.query::<&Body>().iter() {
            let player = input.player(Player(entity.index as u8));
            if player.pressed("ring") {
                w.emit("rang", entity);
                w.cue(CROSSED, Some(entity), entity.index);
            }
            if player.pressed("tap") && player.released("tap") && !player.held("tap") {
                w.emit("tapped", entity);
            }
            if player.held("hold") && !player.pressed("hold") {
                w.resource_mut::<Wind>().gusts += 1;
            }
        }
    }
}

pub fn ring(sim: &mut Sim, at: u64, player: u8) -> Check {
    let kind = InputKind::Pressed("ring".into());
    sim.input(InputEvent {
        at: Tick(at),
        player: Player(player),
        kind,
    })
    .map_err(text)
}

pub fn bell(rings: &[(u64, u8)]) -> Result<Sim, String> {
    let mut sim = Sim::new::<Bell>((), 11, Identity::default()).map_err(text)?;
    for (at, player) in rings {
        ring(&mut sim, *at, *player)?;
    }
    Ok(sim)
}

macro_rules! hull {
    ($version:ident { $($field:tt)* }, $made:expr) => {
        pub mod $version {
            use exact_game_core::*;

            #[derive(Clone, Copy, Debug, PartialEq, Data)]
            #[data(name = "Hull")]
            pub struct Hull {
                pub armor: u32,
                $($field)*
            }

            components! { saved: [Hull] }

            pub struct Ship;

            impl Game for Ship {
                type Args = ();
                fn registration() -> Registration {
                    Registration::new().list(list())
                }
                fn setup(w: &mut World, _: &()) {
                    for i in 0..3 {
                        w.spawn($made(i));
                    }
                }
                fn tick(_: &mut World, _: &Input, _: &()) {}
            }
        }
    };
}

hull!(first {}, |armor| Hull { armor });
hull!(second { #[data(default)] pub plating: u32, }, |armor| Hull { armor, plating: 7 });
hull!(strict { pub plating: u32, }, |armor| Hull { armor, plating: 7 });

pub mod other {
    use exact_game_core::*;

    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    pub struct Mast {
        pub height: u32,
    }

    components! { saved: [Mast] }

    pub struct Ship;

    impl Game for Ship {
        type Args = ();
        fn registration() -> Registration {
            Registration::new().list(list())
        }
        fn setup(_: &mut World, _: &()) {}
        fn tick(_: &mut World, _: &Input, _: &()) {}
    }
}

/// One game at two versions of its arguments: the second adds a defaulted field.
macro_rules! tuned {
    ($version:ident { $($field:tt)* }) => {
        pub mod $version {
            use exact_game_core::*;

            #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
            #[data(name = "Tuning")]
            pub struct Tuning {
                pub speed: u32,
                $($field)*
            }

            pub struct Tuned;

            impl Game for Tuned {
                type Args = Tuning;
                fn registration() -> Registration {
                    exact_game_drift::Drift::registration()
                }
                fn setup(_: &mut World, _: &Tuning) {}
                fn tick(w: &mut World, _: &Input, args: &Tuning) {
                    w.emit("speed", args.speed);
                }
            }
        }
    };
}

tuned!(slow {});
tuned!(fast { #[data(default)] pub boost: u32, });

/// Entities with a transform, of which one in `movers` moves each tick; a camera
/// that follows the tick, through a lens the view's shape picks. It registers the
/// core's list alone.
pub struct Orbit;

impl Game for Orbit {
    type Args = Args;
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(w: &mut World, args: &Args) {
        for i in 0..args.bodies {
            w.spawn(Transform(math::Pose {
                translation: math::Vec3::new(i as f32, 0.0, 0.0),
                ..math::Pose::IDENTITY
            }));
        }
    }
    fn tick(w: &mut World, _: &Input, args: &Args) {
        w.query::<&mut Transform>()
            .for_each_entity(|entity, mut transform| {
                if args.movers > 0 && entity.index.is_multiple_of(args.movers) {
                    transform.0.translation.y += 1.0;
                }
            });
    }
    fn view(w: &Read, v: &mut ViewTick) {
        let size = v.size_points();
        let lens = match size.width > size.height {
            true => Lens::orthographic(10.0),
            false => Lens::perspective(1.0, 0.1),
        };
        let translation = math::Vec3::new(0.0, w.tick().0 as f32, size.width);
        let pose = math::Pose {
            translation,
            ..math::Pose::IDENTITY
        };
        v.camera(Camera::new(pose, lens));
    }
}
