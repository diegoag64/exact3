//! A steady frame does not reallocate its byte arena: the renderer reserves what
//! the view's last frame wrote before the view's next is written. Counted at
//! 1,000 and 64,000 moving looks, for one view and for two views of different
//! sizes drawn one after the other, also across a resize of one view and across
//! a rebuild. The first two rounds may grow it, and so may the round after a
//! rebuild, whose first frame makes every resource again.

use crate::common;

use common::*;
use exact_game_core::*;
use exact_game_render_core::RenderFault;

/// What happens before the fifth round.
#[derive(Clone, Copy, PartialEq)]
enum Event {
    Nothing,
    Resize,
    Rebuild,
}

/// A view under an id, of a size in pixels.
fn sized(id: u32, [width, height]: [f32; 2]) -> View {
    View::new(ViewId(id), Size { width, height }, 1.0)
}

/// For each of ten rounds, the frames that outgrew their arena when `views` views
/// of different sizes are drawn one after the other.
fn grown(n: u32, views: u32, event: Event, fault: Option<RenderFault>) -> Vec<u64> {
    let settings = Settings::default();
    let mut sim = stage(n);
    sim.edit(|w| {
        w.query::<&mut Actor>().for_each(|mut actor| {
            actor.step = math::Vec3::new(0.001, 0.0, 0.0);
            actor.until = u64::MAX;
        });
    });
    let mut all: Vec<View> = [[256.0, 256.0], [96.0, 64.0]]
        .into_iter()
        .take(views as usize)
        .enumerate()
        .map(|(i, size)| sized(i as u32, size))
        .collect();
    let mut renderer = renderer(fault);
    renderer.advance(
        &mut sim,
        &mut all.iter_mut().collect::<Vec<_>>(),
        2,
        &settings,
    );
    let mut generation = 1;
    let mut rounds = Vec::new();
    for round in 0..10 {
        match (round, event) {
            (4, Event::Resize) => all[views as usize - 1].resize(
                Size {
                    width: 320.0,
                    height: 200.0,
                },
                1.0,
            ),
            (4, Event::Rebuild) => {
                generation += 1;
                renderer.rebuild(generation);
            }
            _ => {}
        }
        sim.step(1);
        sim.present(&settings);
        renderer.sync(&sim, &[]);
        for view in &mut all {
            sim.view(view, &settings);
        }
        renderer.sync(&sim, &all.iter().collect::<Vec<_>>());
        let before = renderer.counters().arenas_grown;
        for (i, view) in all.iter().enumerate() {
            drop(renderer.frame(&sim, view, 1.0, target(i as u32, generation)));
        }
        rounds.push(renderer.counters().arenas_grown - before);
    }
    rounds
}

/// The frames that outgrew their arena in the rounds the law counts: every round
/// after the first two but a rebuild's.
fn regrown(n: u32, views: u32, event: Event, fault: Option<RenderFault>) -> u64 {
    let rebuilt = |round: usize| event == Event::Rebuild && round == 4;
    let rounds = grown(n, views, event, fault).into_iter().enumerate();
    rounds
        .filter(|&(r, _)| r >= 2 && !rebuilt(r))
        .map(|(_, g)| g)
        .sum()
}

const EVENTS: [Event; 3] = [Event::Nothing, Event::Resize, Event::Rebuild];

/// The rounds the law counts.
#[cfg(debug_assertions)]
fn counted(event: Event) -> u64 {
    8 - u64::from(event == Event::Rebuild)
}

#[test]
fn a_steady_frame_does_not_reallocate_its_arena() {
    for (n, views, event) in cases([1, 2]) {
        assert_eq!(regrown(n, views, event, None), 0, "N = {n}, {views} views");
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_an_unreserved_arena_is_refused() {
    let fault = Some(RenderFault::ArenaUnreserved);
    for (n, views, event) in cases([1, 2]) {
        let all = u64::from(views) * counted(event);
        assert_eq!(
            regrown(n, views, event, fault),
            all,
            "N = {n}, {views} views"
        );
    }
}

/// The view drawn first takes the uploads, and the other's smaller frame
/// replaces a reservation they share: the first outgrows it every round.
#[cfg(debug_assertions)]
#[test]
fn seeded_one_reservation_for_every_view_is_refused() {
    let fault = Some(RenderFault::ArenaShared);
    for (n, views, event) in cases([2]) {
        assert_eq!(regrown(n, views, event, fault), counted(event), "N = {n}");
    }
}

/// Every size, view count and event.
fn cases<const V: usize>(views: [u32; V]) -> impl Iterator<Item = (u32, u32, Event)> {
    let sizes = [1_000, 64_000].into_iter();
    let views = sizes.flat_map(move |n| views.into_iter().map(move |v| (n, v)));
    views.flat_map(|(n, v)| EVENTS.into_iter().map(move |e| (n, v, e)))
}
