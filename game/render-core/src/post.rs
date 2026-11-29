//! Shared effect paths reached only through a post producer's registration.

use crate::gpu::Writer;
use crate::poses::ViewKey;
use crate::renderer::Seat;
use crate::{RenderFault, Renderer, ScheduledPass, SCHEDULE};
use exact_game_core::{Sim, View, ViewId};
use exact_gpu_device::{Frame, PresentTarget};

pub(crate) struct PostHooks {
    pub draw: fn(&mut Renderer, &Sim, &View, f32, PresentTarget, &[ScheduledPass]) -> Frame,
    pub scheduled: Option<crate::phases::Draw>,
    pub prepare_upload: fn(&mut Renderer, &mut Writer),
    pub filter: Option<crate::producer::TargetFilter>,
    pub check: fn(&mut Renderer, &Sim, &View, &mut Seat) -> (bool, bool),
    pub schedule: fn(&mut Renderer, ViewId, &mut Seat),
    pub frame: fn(&mut Renderer, &Sim, &View, f32, PresentTarget) -> Frame,
    pub prepare: fn(&mut Renderer, &mut Writer, ViewId, &[ScheduledPass]),
    pub forget: fn(&mut Renderer, ViewId, &Seat),
}

pub(crate) const HOOKS: PostHooks = PostHooks {
    draw: Renderer::draw_schedule::<false, false>,
    scheduled: None,
    prepare_upload: Renderer::prepare_upload::<false>,
    filter: None,
    check,
    schedule: schedule::<false>,
    frame,
    prepare,
    forget,
};

pub(crate) const LIT: PostHooks = PostHooks {
    draw: Renderer::draw_schedule::<true, false>,
    filter: Some(matches_target),
    check: |renderer, sim, view, seat| {
        let configured = seat.linear_scene != Some(view.linear_scene());
        if configured {
            let post = renderer.post.unwrap().0;
            renderer.slots[post]
                .producer
                .scene(view.id(), view.linear_scene());
            seat.linear_scene = Some(view.linear_scene());
        }
        let (reset, changed) = check(renderer, sim, view, seat);
        (reset || configured, changed || configured)
    },
    ..HOOKS
};
pub(crate) const MULTI: PostHooks = PostHooks {
    draw: Renderer::draw_schedule::<false, true>,
    schedule: schedule::<true>,
    scheduled: Some(Renderer::draw_schedule::<true, true>),
    prepare_upload: Renderer::prepare_upload::<true>,
    ..HOOKS
};
pub(crate) const MULTI_LIT: PostHooks = PostHooks {
    draw: Renderer::draw_schedule::<true, true>,
    schedule: schedule::<true>,
    scheduled: Some(Renderer::draw_schedule::<true, true>),
    prepare_upload: Renderer::prepare_upload::<true>,
    ..LIT
};

fn matches_target(
    registered: &crate::producer::Registered,
    mut id: u32,
    pass: &ScheduledPass,
) -> Option<u32> {
    if let Some((_, linear)) = registered
        .variants
        .iter()
        .find(|(encoded, _)| *encoded == id)
    {
        if pass.encoded_only {
            return None;
        }
        if matches!(pass.target, crate::PassTarget::Linear(..)) {
            id = *linear;
        }
    }
    let pipeline = registered.pipelines.get(id as usize)?;
    (pipeline.role == crate::Role::DepthOnly
        || pipeline.linear == matches!(pass.target, crate::PassTarget::Linear(..)))
    .then_some(id)
}

fn check(renderer: &mut Renderer, sim: &Sim, view: &View, seat: &mut Seat) -> (bool, bool) {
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

fn schedule<const MULTI: bool>(renderer: &mut Renderer, id: ViewId, seat: &mut Seat) {
    let reversed = renderer.fault(RenderFault::PostReversed);
    let skipped = renderer.fault(RenderFault::PostSkipped);
    let post = renderer.post.unwrap().0;
    let had_post = !seat.schedule.is_empty();
    if let Some(schedule) =
        renderer.slots[post]
            .producer
            .schedule(id, seat.pixels, reversed, skipped)
    {
        let retire = had_post
            && (schedule.is_empty()
                || MULTI
                    && seat.schedule.iter().any(|old| {
                        old.color_only && !schedule.iter().any(|new| new.target == old.target)
                    }));
        seat.schedule = schedule;
        if retire {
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
    let draw = renderer.merged.unwrap_or(renderer.post.unwrap().1.draw);
    let frame = draw(renderer, sim, view, phase, target, passes);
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
    if !seat.schedule.is_empty() {
        renderer.retired_post_views.push(view.0);
    }
}
