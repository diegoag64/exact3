//! Shelf completion wakes pending pictures without rereading presented poses.
use exact_game_2d::{Sprite, Sprites};
use exact_game_asset::{
    catalogue, record, Arrival, Cells, Entry, Kind, Picture, Place, Sampling, Shelf, Texture, START,
};
use exact_game_core::{
    math::{Pose, Vec2, Vec3},
    *,
};
use exact_game_fx::{Effect, Emit, Frame as PictureFrame, Id, Named};
use exact_game_render_core::*;
use exact_game_tiles::{Cell, Layer, TileLayer, Tiles};
use std::{
    cell::{Cell as Flag, RefCell},
    rc::Rc,
};

#[derive(Clone, Copy, Data)]
struct Actor(u8, u8);
#[derive(Clone, Copy, Default, Data)]
struct Config(u8, u8, bool);
#[derive(Clone, PartialEq)]
struct Lamp;
components! { saved: [Actor], resources: [Config], looks: [Lamp], }
struct Stage;
impl Game for Stage {
    type Args = Config;
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_2d::list())
            .list(exact_game_fx::list())
            .list(exact_game_tiles::list())
    }
    fn setup(w: &mut World, &Config(pictures, producers, view_only): &Config) {
        w.insert_resource(Config(pictures, producers, view_only));
        for kind in 0..producers {
            w.spawn((
                Actor(kind, 0),
                Transform(pose(100.0, if kind == 0 { -2.0 } else { 0.0 })),
            ));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &Config) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Actor>(w, |_, a, out| match a.0 {
            0 | 3 if !w.resource::<Config>().2 => {
                let replaced = a.0 == 3;
                out.look(emitter(replaced, a.1));
                if a.1 & 4 != 0 {
                    out.look(Sprite::of(Picture(10)).size(Vec2::ONE));
                }
            }
            1 => {
                out.look(Lamp);
                if !w.resource::<Config>().2 {
                    out.look(
                        Sprite::cell(0, Vec2::ONE)
                            .blend(exact_game_2d::Blend::Alpha)
                            .order(exact_game_2d::Order::Y),
                    );
                }
            }
            _ => {}
        });
    }
    fn view(w: &Read, v: &mut ViewTick) {
        w.query::<&Actor>().for_each_entity(|entity, actor| {
            if matches!(actor.0, 0 | 3) {
                v.look(entity, emitter(actor.0 == 3, actor.1));
            }
            if actor.0 == 2 {
                let mut layer = Layer::default();
                layer.set([0, 0], Cell { tile: 1, flags: 0 });
                v.look(entity, TileLayer::new(&layer));
            }
        });
        v.camera(Camera::new(pose(100.0, 0.0), Lens::orthographic(16.0)));
    }
}
fn pose(x: f32, y: f32) -> Pose {
    Pose {
        translation: Vec3::new(x, y, 0.0),
        ..Pose::IDENTITY
    }
}
fn emitter(replaced: bool, changed: u8) -> Emit {
    Emit::burst(Id(u32::from(replaced)))
        .order_y()
        .extent(if changed & 1 != 0 { 2.0 } else { 1.0 })
        .tint(if changed & 2 != 0 {
            [70, 90, 220, 255]
        } else {
            [255; 4]
        })
}
type Visits = Rc<RefCell<Vec<(usize, bool)>>>;
struct Traced<P>(usize, P, Visits, Rc<Flag<bool>>);
impl<P: Producer> Producer for Traced<P> {
    fn forget_view(&mut self, view: ViewId) {
        self.1.forget_view(view);
    }
    fn until(&self, view: ViewId) -> Option<Tick> {
        self.1.until(view)
    }
    fn register(&mut self, r: &mut Registrar<'_>) {
        self.1.register(r);
    }
    fn sync(&mut self, c: &Changes<'_>, out: &mut Records<'_>) {
        self.2.borrow_mut().push((self.0, c.arrival()));
        if !c.arrival() || !self.3.get() {
            self.1.sync(c, out);
        }
    }
    fn draw(&self, role: Role, pass: &mut Pass<'_>) {
        self.1.draw(role, pass);
    }
    fn report(&self, v: &ViewMath, out: &mut Reported<'_>) {
        self.1.report(v, out);
    }
    fn layer(&mut self, binding: u32, layer: u32) -> &mut [u8] {
        self.1.layer(binding, layer)
    }
}
struct Unrelated(Sprites);
impl Producer for Unrelated {
    fn register(&mut self, r: &mut Registrar<'_>) {
        self.0.register_for::<Lamp>(r, "unrelated");
    }
    fn sync(&mut self, c: &Changes<'_>, out: &mut Records<'_>) {
        for (owner, look) in c.of::<Lamp>() {
            let sprite = look.map(|_| Sprite::cell(0, Vec2::ONE));
            if let Some(payload) =
                self.0
                    .sprite_part(out, owner, 0, sprite.as_ref(), Vec2::ZERO, 0.0, 0)
            {
                let record = out.record(owner, 0).expect("sprite part");
                out.set(
                    owner,
                    0,
                    Draw::new(record.sort)
                        .payload(payload)
                        .words(record.words)
                        .told_pose(),
                );
            }
        }
    }
    fn draw(&self, role: Role, pass: &mut Pass<'_>) {
        self.0.draw(role, pass);
    }
    fn report(&self, view: &ViewMath, out: &mut Reported<'_>) {
        self.0.report(view, out);
    }
    fn layer(&mut self, binding: u32, layer: u32) -> &mut [u8] {
        self.0.layer(binding, layer)
    }
}
struct Rig {
    sim: Sim,
    renderer: Renderer,
    view: View,
    arrival: Arrival,
    shelf: Shelf,
    #[cfg(debug_assertions)]
    arrival_seed: Rc<Flag<u8>>,
    records: Vec<(u64, Vec<u8>)>,
    visits: Visits,
    #[cfg(debug_assertions)]
    asleep: Rc<Flag<bool>>,
}
impl Rig {
    fn new() -> Self {
        Self::configured(2, 3, false)
    }
    fn configured(pictures: u8, producers: u8, early: bool) -> Self {
        Self::scoped(pictures, producers, early, false)
    }
    fn scoped(pictures: u8, producers: u8, early: bool, view_only: bool) -> Self {
        let kept = u64::from(pictures.min(2) - 1);
        let mut records = Vec::new();
        let entries: Vec<_> = (0..u64::from(pictures))
            .map(|i| {
                let data = record::write_picture(
                    [2, 2],
                    Sampling::Nearest,
                    0,
                    record::Cut::Grid { cols: 1, rows: 1 },
                    &[30 + i as u8, 220, 70, 255].repeat(4),
                );
                let mut hash = data::Hasher::new();
                hash.bytes(&data);
                let digest = hash.finish();
                let entry = Entry {
                    handle: 10 + i,
                    digest,
                    group: START,
                    bytes: data.len() as u32,
                    kind: Kind::Picture,
                    place: if i == kept {
                        Place::Own
                    } else {
                        Place::Nearest
                    },
                    sampling: Sampling::Nearest,
                    border: 0,
                    layer: if i == kept {
                        u32::MAX
                    } else {
                        u32::from(i == 2)
                    },
                    origin: [0, 0],
                    size: [2, 2],
                    cells: Cells::Grid([1, 1]),
                    keepers: if i == kept { 2 } else { 0 },
                };
                records.push((digest, data));
                entry
            })
            .collect();
        let shelf = Shelf::default();
        let mut arrival = Arrival::begin(
            &shelf,
            catalogue::write(2, [u32::from(pictures - 1), 0], &entries, &[]),
            4096,
        )
        .unwrap();
        const FRAMES: [PictureFrame; 1] = [PictureFrame::Picture {
            picture: Picture(10),
            frame: 0,
        }];
        const OTHER: [PictureFrame; 1] = [PictureFrame::Picture {
            picture: Picture(11),
            frame: 0,
        }];
        let effect = |frames| {
            Effect::burst(1)
                .life(12)
                .size(1.0, 1.0)
                .sphere(0.5)
                .frames(frames)
                .definition()
        };
        let effects = [
            Named::new("first", effect(&FRAMES)),
            Named::new("second", effect(if kept == 0 { &FRAMES } else { &OTHER })),
        ];
        let sprites = Sprites::kept(&shelf, Texture(10 + kept))
            .pictures(&shelf)
            .particles_reported_with(&effects, Default::default());
        #[cfg(debug_assertions)]
        let arrival_seed: Rc<Flag<u8>> = Rc::default();
        #[cfg(debug_assertions)]
        let sprites = {
            let mut sprites = sprites;
            sprites.seed_particle_sync(arrival_seed.clone());
            sprites
        };
        let mut renderer = Renderer::new(exact_gpu_device::Capabilities::default(), 1, 1);
        let visits = Visits::default();
        let asleep: Rc<Flag<bool>> = Rc::default();
        renderer.add(Traced(0, sprites, visits.clone(), asleep.clone()));
        renderer.add(Traced(
            1,
            Unrelated(Sprites::kept(&shelf, Texture(10 + kept))),
            visits.clone(),
            Rc::default(),
        ));
        if producers == 3 {
            renderer.add(Traced(
                2,
                Tiles::new(exact_game_2d::Atlas::flat(1, 1, &[[40, 80, 120, 255]])),
                visits.clone(),
                Rc::default(),
            ));
        }
        let mut sim = Sim::new::<Stage>(
            Config(pictures, producers, view_only),
            1,
            Identity::default(),
        )
        .unwrap();
        let mut view = View::new(
            ViewId(0),
            Size {
                width: 64.0,
                height: 64.0,
            },
            1.0,
        );
        if early {
            for (digest, bytes) in &records {
                arrival.record(*digest, bytes.clone()).unwrap();
            }
            arrival
                .step(&mut |target, rect, bytes| {
                    exact_game_2d::write_rows(&mut renderer, target, rect, bytes)
                })
                .unwrap();
        }
        renderer.advance(&mut sim, &mut [&mut view], 0, &Settings::default());
        visits.borrow_mut().clear();
        Self {
            sim,
            renderer,
            view,
            arrival,
            shelf,
            #[cfg(debug_assertions)]
            arrival_seed,
            records,
            visits,
            #[cfg(debug_assertions)]
            asleep,
        }
    }
    fn write(&mut self, i: usize) {
        let (digest, bytes) = &self.records[i];
        self.arrival.record(*digest, bytes.clone()).unwrap();
        self.arrival
            .step(&mut |target, rect, bytes| {
                exact_game_2d::write_rows(&mut self.renderer, target, rect, bytes)
            })
            .unwrap();
    }
    fn sync(&mut self) {
        self.visits.borrow_mut().clear();
        self.renderer.sync(&self.sim, &[&self.view]);
    }
}
#[path = "shelf_model/mod.rs"]
mod model;
#[path = "shelf_model/pictures.rs"]
mod pictures;
