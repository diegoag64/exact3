//! Shared owner actionability resolution used by `click_owner` and JSONL `observe` (LLP 1214.000 D4).
use crate::types::{LookSnapshot, LookSummary, OwnerActionability};
use exact_game_core::Owner;

fn clipped_center(rect_px: [f32; 4], view_size_px: [u32; 2]) -> Option<[f32; 2]> {
    if !rect_px.iter().all(|v| v.is_finite()) {
        return None;
    }
    let w = view_size_px[0] as f32;
    let h = view_size_px[1] as f32;
    let x0 = rect_px[0].clamp(0.0, w);
    let y0 = rect_px[1].clamp(0.0, h);
    let x1 = rect_px[2].clamp(0.0, w);
    let y1 = rect_px[3].clamp(0.0, h);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    Some([(x0 + x1) * 0.5, (y0 + y1) * 0.5])
}

fn finite_point(pt: Option<[f32; 2]>) -> Option<[f32; 2]> {
    pt.filter(|p| p[0].is_finite() && p[1].is_finite())
}

fn summarize_owner_looks(
    owner: Owner,
    matches: &[&LookSummary],
    view_size_px: [u32; 2],
) -> OwnerActionability {
    let mut union = [
        f32::INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NEG_INFINITY,
    ];
    let mut has_finite_rect = false;
    for m in matches {
        if m.rect_px.iter().all(|v| v.is_finite()) {
            has_finite_rect = true;
            union[0] = union[0].min(m.rect_px[0]);
            union[1] = union[1].min(m.rect_px[1]);
            union[2] = union[2].max(m.rect_px[2]);
            union[3] = union[3].max(m.rect_px[3]);
        }
    }
    let rect_px = if has_finite_rect { union } else { [0.0; 4] };
    let occlusion_checked = matches.iter().any(|m| m.visible_pixels.is_some());
    if occlusion_checked {
        if let Some(vis) = matches.iter().find(|m| m.visible_pixels.unwrap_or(0) > 0) {
            let pt = finite_point(vis.visible_point_px)
                .or_else(|| clipped_center(vis.rect_px, view_size_px));
            return OwnerActionability {
                owner,
                rect_px,
                actionable: pt.is_some(),
                action_point_px: pt,
                occlusion_checked: true,
                occluded: false,
                occluded_by: Vec::new(),
            };
        }
        let mut occluded_by = Vec::new();
        for m in matches {
            occluded_by.extend(m.occluded_by.iter().cloned());
        }
        return OwnerActionability {
            owner,
            rect_px,
            actionable: false,
            action_point_px: None,
            occlusion_checked: true,
            occluded: true,
            occluded_by,
        };
    }
    let pt = if has_finite_rect {
        clipped_center(union, view_size_px)
    } else {
        None
    };
    OwnerActionability {
        owner,
        rect_px,
        actionable: pt.is_some(),
        action_point_px: pt,
        occlusion_checked: false,
        occluded: false,
        occluded_by: Vec::new(),
    }
}

/// Shared actionability resolver used by both `click_owner` and JSONL `observe` (`LLP 1214.000` D4).
pub(crate) fn resolve_owner_actionability(
    snap: &LookSnapshot,
    target: &Owner,
) -> Option<OwnerActionability> {
    let matches: Vec<&LookSummary> = snap.seen.iter().filter(|s| &s.owner == target).collect();
    if matches.is_empty() {
        return None;
    }
    Some(summarize_owner_looks(
        target.clone(),
        &matches,
        snap.view_size_px,
    ))
}

/// Groups `snap.seen` by owner in deterministic first-seen order, returning `(entries, truncated)`.
pub(crate) fn group_owner_actionability(
    snap: &LookSnapshot,
    cap: usize,
) -> (Vec<OwnerActionability>, bool) {
    let mut order: Vec<Owner> = Vec::new();
    for item in &snap.seen {
        if !order.contains(&item.owner) {
            order.push(item.owner.clone());
        }
    }
    let truncated = order.len() > cap;
    let mut out = Vec::with_capacity(order.len().min(cap));
    for owner in order.into_iter().take(cap) {
        let matches: Vec<&LookSummary> = snap.seen.iter().filter(|s| s.owner == owner).collect();
        out.push(summarize_owner_looks(owner, &matches, snap.view_size_px));
    }
    (out, truncated)
}
