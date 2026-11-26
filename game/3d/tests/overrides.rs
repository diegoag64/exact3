//! What a solid's override costs the producer, and what a refused light leaves
//! behind. Counts at 1,000 and 8,000 materials; no device.
#![cfg(not(target_arch = "wasm32"))]
// A release build runs the refusal alone: the counts are development-only.
#![cfg_attr(not(debug_assertions), allow(dead_code))]

use exact_game_3d::{Environment, Material, MaterialId, Shape, ShapeId, Solid, Solids, Sun};
use exact_game_3d::{Fog, SolidsFault};
use exact_game_core::math::{Pose, Vec3};
use exact_game_core::*;
use exact_game_render_core::{
    Changes, Pass, Producer, Records, Registrar, RenderCounters, Renderer, Reported, Role, ViewMath,
};
use std::cell::RefCell;
use std::rc::Rc;

/// A team's colour: the solid of an entity that has one wears it as an
/// override of its material's base colour.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Team {
    pub red: u8,
}

/// An environment the world declares when `on`, with this ambient scale.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Sky {
    pub on: bool,
    pub ambient: f32,
}

components! { saved: [Team], resources: [Sky] }

/// `count` entities, each a plane of its own material; the first `teams` wear a
/// team's colour. `refused`: from the start, a sun and an environment with a
/// negative ambient.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Args {
    count: u32,
    teams: u32,
    refused: bool,
}

struct Many;

impl Game for Many {
    type Args = Args;
    fn registration() -> Registration {
        Registration::new()
            .list(exact_game_3d::list())
            .list(exact_game_render_core::list())
            .list(list())
    }
    fn setup(w: &mut World, args: &Args) {
        w.insert_resource(Sky {
            on: args.refused,
            ambient: -(args.refused as u32 as f32),
        });
        for n in 0..args.count {
            let entity = w.spawn(Transform(Pose::IDENTITY));
            if n < args.teams {
                w.insert(entity, Team { red: 200 });
            }
        }
    }
    fn tick(_: &mut World, _: &Input, _: &Args) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.global(|out| {
            let sky = *out.resource::<Sky>(w);
            if sky.ambient < 0.0 {
                out.instance("sun").look(Sun::new(-Vec3::Y, 1000.0));
            }
            if sky.on {
                let environment = Environment {
                    ambient: sky.ambient,
                    fog: Fog::default(),
                    ..Environment::day()
                };
                out.instance("sky").look(environment);
            }
        });
        p.each::<Transform>(w, |entity, _, out| {
            let solid = Solid::new(ShapeId(0), MaterialId(entity.index));
            match w.get::<Team>(entity) {
                Some(team) => out.look(solid.base([team.red as f32 / 255.0, 0.1, 0.1, 1.0])),
                None => out.look(solid),
            };
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        let pose = Pose {
            translation: Vec3::new(0.0, 0.0, 10.0),
            ..Pose::IDENTITY
        };
        v.camera(Camera::new(pose, Lens::perspective(1.0, 0.1)));
    }
}

/// The producer, shared with the test so it can read what it counted.
struct Shared(Rc<RefCell<Solids>>);

impl Producer for Shared {
    fn register(&mut self, r: &mut Registrar<'_>) {
        self.0.borrow_mut().register(r)
    }
    fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
        self.0.borrow_mut().sync(changes, out)
    }
    fn draw(&self, role: Role, pass: &mut Pass<'_>) {
        self.0.borrow().draw(role, pass)
    }
    fn report(&self, view: &ViewMath, out: &mut Reported<'_>) {
        self.0.borrow().report(view, out)
    }
}

struct Wrote {
    records: u64,
    payloads: u64,
    /// Counted in a development build alone.
    #[cfg(debug_assertions)]
    live: u64,
}

struct Setup {
    sim: Sim,
    view: View,
    renderer: Renderer,
    solids: Rc<RefCell<Solids>>,
}

impl Setup {
    fn new(args: Args, faults: &[SolidsFault]) -> Setup {
        let mut sim = Sim::new::<Many>(args, 1, Identity::default()).unwrap();
        let size = Size {
            width: 16.0,
            height: 16.0,
        };
        let mut view = View::new(ViewId(0), size, 1.0).lit();
        let mut solids = Solids::new();
        solids.shape(Shape::plane(0.5, 0.5));
        for n in 0..args.count {
            solids.material(Material::new([0.5, (n % 7) as f32 / 7.0, 0.5]));
        }
        for fault in faults {
            solids.inject(*fault);
        }
        let solids = Rc::new(RefCell::new(solids));
        let mut renderer = Renderer::new(Default::default(), 1, 1);
        renderer.add(Shared(solids.clone()));
        renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
        Setup {
            sim,
            view,
            renderer,
            solids,
        }
    }

    /// The records and payloads written over an edit and the advance that
    /// reads it, and the payloads live after.
    fn step(&mut self, edit: impl FnOnce(&mut World)) -> Wrote {
        let was = self.renderer.counters();
        self.sim.edit(edit);
        let settings = Settings::default();
        self.renderer
            .advance(&mut self.sim, &mut [&mut self.view], 0, &settings);
        let now: RenderCounters = self.renderer.counters();
        Wrote {
            records: now.records_written - was.records_written,
            payloads: now.payloads_written - was.payloads_written,
            #[cfg(debug_assertions)]
            live: now.payloads_live,
        }
    }
}

const FIRST: Entity = Entity {
    index: 0,
    generation: 0,
};

/// Changing one solid's override, among `count` each with a material and an
/// override of its own: the material rows the producer read, and what it wrote.
#[cfg(debug_assertions)]
fn one_override(count: u32, faults: &[SolidsFault]) -> (u64, u64, u64) {
    let mut setup = Setup::new(
        Args {
            count,
            teams: count,
            ..Args::default()
        },
        faults,
    );
    let visits = setup.solids.borrow().visits();
    let wrote = setup.step(|w| w.insert(FIRST, Team { red: 20 }));
    let visits = setup.solids.borrow().visits() - visits;
    eprintln!("{count} materials: one override read {visits} material rows");
    (visits, wrote.records, wrote.payloads)
}

/// Stated before the run: one changed override reads its own material's row
/// and no other, at both sizes, and writes its payload alone.
#[cfg(debug_assertions)]
fn one_override_is_constant(faults: &[SolidsFault]) -> Result<(), String> {
    for count in [1_000, 8_000] {
        let (visits, records, payloads) = one_override(count, faults);
        if visits > 1 || (records, payloads) != (0, 1) {
            return Err(format!(
                "{count}: {visits} rows read, {records} records and {payloads} payloads written"
            ));
        }
    }
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
fn changing_one_override_reads_one_material() {
    one_override_is_constant(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_ownership_scan_is_refused() {
    let refused = one_override_is_constant(&[SolidsFault::OwnershipScanned]).unwrap_err();
    eprintln!("seeded: {refused}");
}

/// A material whose only solid starts with an override: its shared payload is
/// allocated then, so taking the override away writes one record and no
/// payload, and the solid's own payload is freed. Live payloads: the lights',
/// the material's and the solid's; then two.
#[cfg(debug_assertions)]
fn overridden_from_the_start(faults: &[SolidsFault]) -> Result<(), String> {
    let args = Args {
        count: 1,
        teams: 1,
        ..Args::default()
    };
    let mut setup = Setup::new(args, faults);
    let live = setup.renderer.counters().payloads_live;
    let wrote = setup.step(|w| {
        w.remove::<Team>(FIRST);
    });
    let read = (live, wrote.records, wrote.payloads, wrote.live);
    eprintln!("live {live}; removing the override wrote {read:?}");
    match read == (3, 1, 0, 2) {
        true => Ok(()),
        false => Err(format!(
            "live, records, payloads, live after: {read:?}, not (3, 1, 0, 2)"
        )),
    }
}

#[cfg(debug_assertions)]
#[test]
fn removing_a_first_override_writes_one_record() {
    overridden_from_the_start(&[]).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_shared_payload_allocated_late_is_refused() {
    let refused = overridden_from_the_start(&[SolidsFault::SharedAtPlainUse]).unwrap_err();
    eprintln!("seeded: {refused}");
}

/// An environment that arrives with a negative ambient is refused before the
/// producer writes anything: no record, no payload.
fn refused_environment(faults: &[SolidsFault]) -> (String, u64, u64) {
    let mut setup = Setup::new(
        Args {
            count: 1,
            ..Args::default()
        },
        faults,
    );
    let was = setup.renderer.counters();
    let refused = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        setup.step(|w| {
            *w.resource_mut::<Sky>() = Sky {
                on: true,
                ambient: -1.0,
            }
        })
    }));
    let message = match refused.map(drop).unwrap_err().downcast::<String>() {
        Ok(message) => *message,
        Err(error) => error.downcast_ref::<&str>().unwrap().to_string(),
    };
    let now = setup.renderer.counters();
    let records = now.records_written - was.records_written;
    let payloads = now.payloads_written - was.payloads_written;
    eprintln!("{message}: {records} records and {payloads} payloads written");
    (message, records, payloads)
}

#[test]
fn a_refused_environment_changes_nothing() {
    let (message, records, payloads) = refused_environment(&[]);
    assert!(message.contains("an `Environment`"), "{message}");
    assert_eq!((records, payloads), (0, 0));
}

#[cfg(debug_assertions)]
#[test]
fn seeded_light_checked_late_is_refused() {
    let (message, records, payloads) = refused_environment(&[SolidsFault::LightsCheckedLate]);
    assert!(message.contains("an `Environment`"), "{message}");
    assert_ne!((records, payloads), (0, 0));
}

/// A world whose first present holds a sun and an environment with a negative
/// ambient: the first sync is refused before the producer allocates or holds
/// anything, the lights' payload included.
fn refused_first(faults: &[SolidsFault]) -> (String, u64, u64) {
    let args = Args {
        refused: true,
        ..Args::default()
    };
    let mut sim = Sim::new::<Many>(args, 1, Identity::default()).unwrap();
    let size = Size {
        width: 16.0,
        height: 16.0,
    };
    let mut view = View::new(ViewId(0), size, 1.0).lit();
    let mut solids = Solids::new();
    solids.shape(Shape::plane(0.5, 0.5));
    for fault in faults {
        solids.inject(*fault);
    }
    let mut renderer = Renderer::new(Default::default(), 1, 1);
    renderer.add(solids);
    let refused = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        renderer.advance(&mut sim, &mut [&mut view], 1, &Settings::default());
    }));
    let message = match refused.unwrap_err().downcast::<String>() {
        Ok(message) => *message,
        Err(error) => error.downcast_ref::<&str>().unwrap().to_string(),
    };
    let now = renderer.counters();
    eprintln!(
        "{message}: {} records and {} payloads written",
        now.records_written, now.payloads_written
    );
    (message, now.records_written, now.payloads_written)
}

#[test]
fn a_refused_first_sync_allocates_nothing() {
    let (message, records, payloads) = refused_first(&[]);
    assert!(message.contains("an `Environment`"), "{message}");
    assert_eq!((records, payloads), (0, 0));
}

#[cfg(debug_assertions)]
#[test]
fn seeded_lights_allocated_before_their_check_are_refused() {
    let (message, records, payloads) = refused_first(&[SolidsFault::LightsCheckedLate]);
    assert!(message.contains("an `Environment`"), "{message}");
    assert_ne!((records, payloads), (0, 0));
}
