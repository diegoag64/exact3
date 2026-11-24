//! Shared effect paths reached only through a post producer's registration.

use crate::gpu::Writer;
use crate::poses::ViewKey;
use crate::renderer::Seat;
use crate::{RenderFault, Renderer, ScheduledPass, SCHEDULE};
use exact_game_core::{Sim, View, ViewId};
use exact_gpu_device::{Frame, PresentTarget};

pub(crate) struct PostHooks {
    pub check: fn(&Renderer, &Sim, &View, &mut Seat) -> (bool, bool),
    pub schedule: fn(&mut Renderer, ViewId, &mut Seat),
    pub frame: fn(&mut Renderer, &Sim, &View, f32, PresentTarget) -> Frame,
    pub prepare: fn(&mut Renderer, &mut Writer, ViewId, &[ScheduledPass]),
    pub forget: fn(&mut Renderer, ViewId, &Seat),
}

pub(crate) const HOOKS: PostHooks = PostHooks {
    check,
    schedule,
    frame,
    prepare,
    forget,
};

fn check(renderer: &Renderer, sim: &Sim, view: &View, seat: &mut Seat) -> (bool, bool) {
    let looks = view.looks();
    let reset = seat.presentation.as_ref() != view.presentation_generation();
    let changed = seat
        .serial
        .is_none_or(|since| looks.starts_over(since) || looks.changes(since).next().is_some());
    for change in looks.changes(seat.serial.unwrap_or(0)) {
        if change.owner().ordered_ordinal("exact.post").is_some()
            && !renderer.producer_of.contains_key(change.look())
        {
            crate::refusal::post_unlisted(
                sim.registered_name(change.look())
                    .unwrap_or("unknown effect"),
            );
        }
    }
    seat.presentation = view.presentation_generation().cloned();
    (reset, changed)
}

fn schedule(renderer: &mut Renderer, id: ViewId, seat: &mut Seat) {
    let reversed = renderer.fault(RenderFault::PostReversed);
    let skipped = renderer.fault(RenderFault::PostSkipped);
    let post = renderer.post.unwrap().0;
    let had_post = !seat.schedule.is_empty();
    if let Some(schedule) =
        renderer.slots[post]
            .producer
            .schedule(id, seat.pixels, reversed, skipped)
    {
        seat.schedule = schedule;
        if had_post && seat.schedule.is_empty() {
            renderer.retired_post_views.push(id.0);
        }
    }
}

fn frame(
    renderer: &mut Renderer,
    sim: &Sim,
    view: &View,
    phase: f32,
    target: PresentTarget,
) -> Frame {
    let id = renderer.id(view);
    let schedule = std::mem::take(&mut renderer.seats.get_mut(ViewKey(id)).unwrap().schedule);
    let passes = if schedule.is_empty() {
        &SCHEDULE[..]
    } else {
        &schedule
    };
    let frame = renderer.frame_scheduled(sim, view, phase, target, passes);
    renderer.seats.get_mut(ViewKey(id)).unwrap().schedule = schedule;
    frame
}

fn prepare(renderer: &mut Renderer, writer: &mut Writer, id: ViewId, passes: &[ScheduledPass]) {
    for retired in std::mem::take(&mut renderer.retired_post_views) {
        renderer.gpu.release_named(writer, retired);
    }
    if (renderer.fault(RenderFault::PostSweepEveryFrame) && passes == SCHEDULE)
        || (renderer.fault(RenderFault::PostTargetsEveryFrame)
            && passes.iter().any(|pass| pass.post.is_some()))
    {
        renderer.gpu.release_named(writer, id.0);
    }
}

fn forget(renderer: &mut Renderer, view: ViewId, seat: &Seat) {
    let post = renderer.post.unwrap().0;
    renderer.slots[post].producer.forget_view(view);
    if !seat.schedule.is_empty() {
        renderer.retired_post_views.push(view.0);
    }
}
