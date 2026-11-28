//! Particle reports use the same displayed time and order as their draws.
mod common;
use common::*;
use exact_game_2d::{Sprite, Sprites};
use exact_game_core::{math::Vec2, *};
use exact_game_fx::{effects, Effect, Emit};

effects! { hz: 60; pub SPARK = Effect::burst(24).life(36).speed(3.0, 7.0); }
struct Scene;
impl Game for Scene {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
            .list(exact_game_2d::list())
            .list(exact_game_fx::list())
    }
    fn setup(w: &mut World, _: &()) {
        w.spawn(Transform(at(0.0, 0.0, 0.0)));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Transform>(w, |_, _, out| {
            out.look(Sprite::cell(0, Vec2::ONE));
            out.look(Emit::burst(SPARK).seed(19));
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(math::Pose::IDENTITY, Lens::orthographic(8.0)));
    }
}
fn complete(seed: bool) -> Check {
    let mut sim = Sim::new::<Scene>((), 1, Identity::default()).unwrap();
    let mut renderer = new_renderer(
        Sprites::without_atlas().particles_reported_with(EFFECTS, Default::default()),
        1,
    );
    let mut view = view(128, 128, 1.0);
    renderer.advance(&mut sim, &mut [&mut view], 0, &Settings::default());
    let mut report = renderer.report(&sim, &view, 1.0);
    if seed {
        report.seen.truncate(1);
    }
    ensure!(
        report.seen.len() == 25,
        "sprite and 24 particles: got {}",
        report.seen.len()
    );
    Ok(())
}
#[test]
fn each_living_particle_is_reported_in_place() {
    complete(false).unwrap();
}
#[cfg(debug_assertions)]
#[test]
fn seeded_emitter_only_report_is_refused() {
    refused(complete(true), "sprite and 24 particles");
}

#[test]
fn reports_keep_the_old_clock_and_carry_the_actual_frame_time() {
    use exact_game_render_core::*;
    use std::{cell::RefCell, rc::Rc};
    type Clocks = Rc<RefCell<Vec<(Tick, f32, (Tick, f32))>>>;
    struct Observe(Sprites, Clocks);
    impl Producer for Observe {
        fn register(&mut self, r: &mut Registrar<'_>) {
            self.0.register(r);
        }
        fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
            self.0.sync(changes, out);
        }
        fn draw(&self, role: Role, pass: &mut Pass<'_>) {
            self.0.draw(role, pass);
        }
        fn report(&self, _: &ViewMath, out: &mut Reported<'_>) {
            self.1
                .borrow_mut()
                .push((out.tick(), out.phase(), out.frame_time()));
        }
    }
    let rows = Rc::new(RefCell::new(Vec::new()));
    let mut r = new_renderer(Observe(Sprites::without_atlas(), rows.clone()), 1);
    let mut s = Sim::new::<Scene>((), 1, Identity::default()).unwrap();
    let mut v = view(128, 128, 1.0);
    for tick in 0u64..=2 {
        r.advance(
            &mut s,
            &mut [&mut v],
            u64::from(tick != 0),
            &Settings::default(),
        );
        for phase in [0.0, 0.5, 1.0] {
            rows.borrow_mut().clear();
            r.report(&s, &v, phase);
            assert!(!rows.borrow().is_empty());
            for &(old_tick, old_phase, actual) in rows.borrow().iter() {
                assert_eq!((old_tick, old_phase), (Tick(tick.saturating_sub(1)), phase));
                assert_eq!(actual, (Tick(tick), phase));
            }
        }
    }
}

fn displayed(seed: u8) -> Check {
    use exact_game_fx::{Content, Particles, Time};
    let (table, _) = EFFECTS.compile(60, 1).unwrap().into_parts();
    let mut s = Sim::new::<Scene>((), 1, Identity::default()).unwrap();
    let mut r = new_renderer(
        Sprites::without_atlas().particles_reported_with(EFFECTS, Default::default()),
        1,
    );
    let mut v = view(128, 128, 1.0);
    for tick in [0, 1, 2, 25, 36, 37] {
        let steps = tick - s.tick().0;
        r.advance(&mut s, &mut [&mut v], steps, &Settings::default());
        for phase in [0.0, 0.5, 1.0] {
            let read_phase = if seed == 1 { 0.0 } else { phase };
            let mut report = r.report(&s, &v, read_phase);
            if let Some((at, detail)) = report.particles.as_mut().and_then(|rows| rows.first_mut())
            {
                match seed {
                    2 => detail.2 .0 = Tick(7),
                    3 => detail.0 *= 2.0,
                    4 => detail.1[0] ^= 1,
                    5 => report.seen[*at].placed.rect[0] += 1.0,
                    _ => {}
                }
            }
            let owner = Owner::Entity(Entity {
                index: 0,
                generation: 0,
            });
            let look = Emit::burst(SPARK).seed(19);
            let particles = Particles {
                effect: table.effect(SPARK).unwrap(),
                look: &look.now,
                owner: &owner,
                pose: math::Pose::IDENTITY,
                ring: None,
                dimensions: 2,
            };
            let time = Time {
                tick: Tick(if phase == 1.0 {
                    tick
                } else {
                    tick.saturating_sub(1)
                }),
                phase: if tick == 0 || phase == 1.0 {
                    0
                } else {
                    (phase * 256.0) as u8
                },
            };
            let expected: Vec<_> = (0..24)
                .filter_map(|slot| particles.at(slot, time).unwrap())
                .collect();
            ensure!(
                report.particles.as_deref().unwrap_or_default().len() == expected.len(),
                "displayed particle count"
            );
            for ((at, detail), particle) in report.particles.iter().flatten().zip(expected) {
                let row = &report.seen[*at];
                ensure!(
                    detail.2 == (particle.birth, particle.phase)
                        && detail.1 == particle.colour
                        && detail.0 == particle.size,
                    "displayed particle fields"
                );
                let x = 64.0 + particle.position.x * 16.0;
                let y = 64.0 - particle.position.y * 16.0;
                let half = particle.size * 8.0;
                ensure!(
                    row.placed
                        .rect
                        .into_iter()
                        .zip([x - half, y - half, x + half, y + half])
                        .all(|(a, b)| (a - b).abs() < 0.0001),
                    "displayed particle rectangle tick={tick} phase={phase}: {:?} expected center={x},{y} half={half}", row.placed.rect
                );
            }
        }
    }
    Ok(())
}
#[test]
fn particles_use_displayed_time_at_zero_birth_midlife_and_death() {
    displayed(0).unwrap();
}
#[cfg(debug_assertions)]
#[test]
fn seeded_old_clock_birth_size_colour_and_rectangle_are_refused() {
    for seed in 1..=5 {
        refused(displayed(seed), "displayed particle");
    }
}

fn sprite_compatibility(seed: bool) -> Check {
    use exact_game_2d::PixelArt;
    use exact_game_render_core::*;
    struct Route(Sprites, bool);
    impl Producer for Route {
        fn register(&mut self, r: &mut Registrar<'_>) {
            self.0.register(r);
        }
        fn sync(&mut self, c: &Changes<'_>, out: &mut Records<'_>) {
            self.0.sync(c, out);
        }
        fn draw(&self, role: Role, out: &mut Pass<'_>) {
            self.0.draw(role, out);
        }
        fn report(&self, view: &ViewMath, out: &mut Reported<'_>) {
            if self.1 {
                Sprites::without_atlas().report(view, out);
            } else {
                self.0.report(view, out);
            }
        }
    }
    struct Snapped;
    impl Game for Snapped {
        type Args = ();
        fn registration() -> Registration {
            Scene::registration()
        }
        fn setup(w: &mut World, _: &()) {
            w.spawn(Transform(at(0.1875, 0.3125, 0.0)));
        }
        fn tick(_: &mut World, _: &Input, _: &()) {}
        fn present(w: &Read, p: &mut Present, settings: &Settings) {
            Scene::present(w, p, settings);
        }
        fn view(_: &Read, v: &mut ViewTick) {
            v.camera(Camera::new(at(0.375, 0.625, 0.0), Lens::orthographic(8.0)));
        }
    }
    for pixel in [false, true] {
        let mut readings = Vec::new();
        for particles in [false, true] {
            let mut s = Sim::new::<Snapped>((), 1, Identity::default()).unwrap();
            let sprites = if pixel {
                Sprites::without_atlas()
                    .pixel_art(PixelArt::new([64, 64]).snapping().parallax(0, 0.375))
            } else {
                Sprites::without_atlas()
            };
            let sprites = if particles {
                sprites.particles_reported_with(EFFECTS, Default::default())
            } else {
                sprites
            };
            let mut r = new_renderer(Route(sprites, seed && particles), 1);
            let mut v = view(128, 128, 1.0);
            if pixel {
                PixelArt::new([64, 64])
                    .snapping()
                    .parallax(0, 0.375)
                    .attach(&mut r, v.id());
            }
            r.advance(&mut s, &mut [&mut v], 2, &Settings::default());
            let report = r.report(&s, &v, 0.5);
            ensure!(
                particles || report.particles.is_none(),
                "ordinary report allocates no particle list"
            );
            let places: Vec<_> = report
                .seen
                .iter()
                .filter(|row| row.record.words[1] & 15 != 14)
                .map(|row| row.placed)
                .collect();
            ensure!(places.len() == 1, "one ordinary place");
            readings.push(places);
        }
        ensure!(
            readings[0] == readings[1],
            "ordinary complete placement differs"
        );
    }
    Ok(())
}
#[test]
fn ordinary_sprite_report_bytes_are_unchanged_with_particles_installed() {
    sprite_compatibility(false).unwrap();
}
#[cfg(debug_assertions)]
#[test]
fn seeded_unsnapped_ordinary_sprite_is_refused() {
    refused(
        sprite_compatibility(true),
        "ordinary complete placement differs",
    );
}
