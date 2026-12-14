//! Pure iOS target admission check shared with `exact check ios` (`LLP 1258.003` D4.2/D4.3).

use exact_core_plan::native_tables::{
    is_alertdialog_role, is_popover_command, is_popover_hide_action, uikit_admits_popover_close,
    uikit_refuses_popover_root,
};
use exact_plan::{ArmsId, BindingKind, BindingsRow, NodesId, NodesRow, Plan};
use exact_schema::{ControlKind, NodeType, PropId};
use std::collections::BTreeSet;
use std::path::Path;

/// One structured iOS target admission refusal with actionable guidance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IosAdmissionRefusal {
    pub key: Option<String>,
    pub message: String,
    pub guidance: Option<String>,
    pub nodes: Vec<exact_plan::NodesId>,
}

/// Maps well-known refused admission keys to concrete author guidance (`LLP 1258.003` D4.3).
pub fn format_refusal_guidance(raw: &str) -> (Option<String>, Option<String>) {
    for (key, hint) in [
        ("style.backdrop_filter", "use `backgroundMaterial=\"thin\"` (or `\"regular\"` / `\"thick\"` / `\"ultra-thin\"`) on Apple hosts instead of CSS `backdrop-filter`"),
        ("list.window-insets", "put padding and gap on the row wrapper inside the virtualized `<list>` rather than `padding`/`gap` directly on `<list>`"),
        ("handlers.event.transformgeometry", r#"If you only need the release, remove `transformDragFor` and `transformgeometry`. Put `gesture="photo-transform()"` and `transformrelease=` on the moving element."#),
        ("handlers.refresh-target", "attach `refresh=` only on `<scroll>` or `<list>` nodes"),
        ("prop.refreshing-target", "attach `refreshing=` only on `<scroll>` or `<list>` nodes"),
    ] {
        if raw.contains(key) {
            return (Some(key.into()), Some(hint.into()));
        }
    }
    (None, None)
}

/// The iOS archive omits the scene colour table, even when the build host has one.
pub(crate) fn ios_links(
    plan: &Plan,
    images: bool,
    tier2: bool,
    native_hints: bool,
    scene_admission: bool,
) -> Result<String, String> {
    exact_core_link::emit_uikit(plan, images, tier2, native_hints, scene_admission)
}

fn last_prop(plan: &Plan, node: &NodesRow, prop: PropId) -> Option<BindingsRow> {
    node.bindings
        .iter()
        .map(|id| plan.binding(id))
        .filter(|b| b.kind == BindingKind::Prop && b.id == prop as u16)
        .last()
}

fn all_closed_words(
    plan: &Plan,
    binding: &BindingsRow,
    mut pred: impl FnMut(&str) -> bool,
) -> bool {
    let mut saw = false;
    let mut ok = true;
    let closed = exact_core_plan::closed_string_words(plan, binding, |word| {
        saw = true;
        ok &= pred(word);
    });
    closed && saw && ok
}

fn single_constant_word(plan: &Plan, binding: &BindingsRow) -> Option<String> {
    let mut first: Option<String> = None;
    let mut unique = true;
    let closed = exact_core_plan::closed_string_words(plan, binding, |word| {
        if word.is_empty() {
            unique = false;
        } else if let Some(prev) = first.as_deref() {
            if prev != word {
                unique = false;
            }
        } else {
            first = Some(word.to_owned());
        }
    });
    if closed && unique {
        first
    } else {
        None
    }
}

fn node_scope(plan: &Plan, node: NodesId) -> Option<TargetScope> {
    let mut arms = Vec::new();
    let mut top = node;
    let (mut parent, mut arm) = (Some(node), None);
    // Each step discards one node or arm. A valid chain cannot be longer than the plan.
    for _ in 0..=plan.nodes.len() + plan.arms.len() {
        if let Some(n) = parent.take() {
            top = n;
            let row = plan.node(n);
            (parent, arm) = (row.parent, row.arm);
            continue;
        }
        let Some(a) = arm.take() else {
            return Some((top, arms));
        };
        arms.push(a);
        let region = plan.region(plan.arm(a).region);
        (parent, arm) = (region.parent, region.arm);
    }
    None
}

type TargetScope = (NodesId, Vec<ArmsId>);

fn collect_alertdialog_popover_targets(plan: &Plan) -> Vec<(String, TargetScope)> {
    let mut candidates = Vec::new();
    let mut shadowed = BTreeSet::new();
    let mut any_open_non_alert_id = false;
    for (idx, node) in plan.nodes.iter().enumerate() {
        let node_id = NodesId(idx as u32);
        let id_binding = last_prop(plan, &node, PropId::Id);
        let guaranteed_popover = last_prop(plan, &node, PropId::Popover)
            .is_some_and(|b| all_closed_words(plan, &b, |_| true));
        let is_alertdialog = last_prop(plan, &node, PropId::AccessibilityRole)
            .is_some_and(|b| all_closed_words(plan, &b, is_alertdialog_role));
        if guaranteed_popover && is_alertdialog {
            if let (Some(id), Some(scope)) = (
                id_binding
                    .as_ref()
                    .and_then(|b| single_constant_word(plan, b)),
                node_scope(plan, node_id),
            ) {
                candidates.push((id, scope));
                continue;
            }
        }
        if let Some(id_b) = id_binding {
            let closed = exact_core_plan::closed_string_words(plan, &id_b, |id| {
                if !id.is_empty() {
                    shadowed.insert(id.to_owned());
                }
            });
            if !closed {
                any_open_non_alert_id = true;
            }
        }
    }
    if any_open_non_alert_id {
        candidates.clear();
    } else {
        candidates.retain(|(id, _)| !shadowed.contains(id));
    }
    candidates
}

pub(crate) fn product_refusals(plan: &Plan, has_canvas: bool, has_world: bool) -> Vec<String> {
    let mut refusals: Vec<_> = crate::selection::kind_refusals(plan, has_canvas || has_world)
        .into_iter()
        .map(|r| format!("{}. {}", r.description, r.guidance.trim_end_matches('.')))
        .collect();
    if has_canvas && exact_apple_stamp::vectors::needed(plan) {
        refusals.push(
            "this Canvas 2D catalogue has no Svg companion; separate those compositions".into(),
        );
    }
    if has_canvas && exact_core_link::plan_uses_material(plan) {
        refusals.push(
            "plans combining Canvas and native glass/materials are not yet supported on Apple"
                .into(),
        );
    }
    if has_canvas && exact_core_link::plan_uses_video(plan) {
        refusals.push("plans combining Canvas and <video> are not yet supported on Apple".into());
    }
    refusals
}

/// Checks whether `plan` is admitted for native iOS without spawning Cargo or Swift.
pub fn admit_ios_plan(
    plan: &Plan,
    app_dir: &Path,
    is_origin: bool,
) -> Result<(), Vec<IosAdmissionRefusal>> {
    check_ios_plan(plan, app_dir, is_origin, true)
}

/// Run UIKit presentation checks even when shared engine admission already refused the plan.
pub fn check_ios_plan(
    plan: &Plan,
    app_dir: &Path,
    is_origin: bool,
    check_links: bool,
) -> Result<(), Vec<IosAdmissionRefusal>> {
    let manifest = contract::Manifest::read(app_dir).map_err(|message| {
        vec![IosAdmissionRefusal {
            nodes: Vec::new(),
            key: None,
            message,
            guidance: Some("repair app.json before checking iOS".into()),
        }]
    })?;
    let mut refusals = Vec::new();
    if let Err(message) = crate::build::haptics::Patterns::for_plan(app_dir, &manifest.json, plan) {
        refusals.push(IosAdmissionRefusal {
            nodes: Vec::new(),
            key: Some("apple.haptics".into()),
            message,
            guidance: Some("check the cue and bundle-relative resource paths in app.json".into()),
        });
    }
    let tier2 = !is_origin && crate::selection::needs_tier2_text(plan);
    let has_world = manifest
        .json
        .get("worlds")
        .and_then(|v| v.as_object())
        .is_some_and(|worlds| !worlds.is_empty());
    let canvas = !has_world && crate::selection::app_drawers_requested(plan, app_dir, false);
    for r in crate::selection::kind_refusals(plan, canvas || has_world) {
        refusals.push(IosAdmissionRefusal {
            key: Some(r.key),
            message: format!("UIKit cannot present {}. {}", r.description, r.guidance),
            guidance: Some(r.guidance),
            nodes: r.nodes,
        });
    }
    for (site, name) in crate::selection::style_refusals_for_product(plan, tier2, canvas) {
        refusals.push(IosAdmissionRefusal {
            nodes: Vec::new(),
            key: Some(format!("host.ios.node.{site}.style.{name}")),
            message: format!("UIKit cannot present {name} on plan node {site}"),
            guidance: Some(if name.ends_with("DragFor") {
                format!("Give {name} one literal ancestor id and bind its release action on the handle. A photo also needs transformgeometry and a clipping parent.")
            } else {
                format!("remove {name} from this node")
            }),
        });
    }
    if is_origin {
        return refusals.is_empty().then_some(()).ok_or(refusals);
    }
    if exact_core_link::plan_uses_native_views(plan) {
        if let Err(err) = crate::build::native_views::select(plan, app_dir, false, false) {
            refusals.push(IosAdmissionRefusal {
                nodes: Vec::new(),
                key: Some("host.ios.native-views.missing-module".into()),
                message: err,
                guidance: Some(
                    "add `modules/apple/*.swift` defining an `ExactModule` subclass and `let exactModule: ExactModule.Type = ...`"
                        .into(),
                ),
            });
        }
    }

    check_uikit_nodes(plan, &mut refusals);
    if !check_links {
        return refusals.is_empty().then_some(()).ok_or(refusals);
    }
    let vectors = crate::selection::native(plan, "Svg");
    let images = crate::selection::native(plan, "Image") || vectors;
    let scene_admission = crate::selection::native(plan, "Head")
        || crate::selection::landmarks(plan)
        || crate::selection::colour_scopes(plan)
        || exact_core_link::plan_uses_set_scheme(plan);
    let native_hints = crate::selection::native_hints(plan)
        || plan
            .bindings
            .iter()
            .any(|b| exact_core_plan::presentation::selects(&b))
        || scene_admission
        || crate::selection::alerts(plan)
        || exact_core_link::dialog_commands_required(plan)
        || crate::selection::visual_effects(plan)
        || crate::selection::snap(plan)
        || crate::selection::navigation_chrome(plan)
        || crate::selection::hrefs(plan)
        || exact_core_link::plan_uses_material(plan)
        || exact_core_link::plan_uses_box_shadow(plan)
        || crate::selection::uses_box_transforms(plan)
        || exact_core_link::plan_uses_scroll_edge(plan)
        || exact_core_link::plan_uses_press_feedback(plan)
        || exact_core_link::plan_uses_animations(plan)
        || exact_core_link::plan_uses_video(plan)
        || exact_core_link::plan_uses_native_views(plan)
        || exact_core_link::plan_uses_refresh(plan)
        || crate::selection::viewport(plan);

    if let Err(err) = ios_links(plan, images, tier2, native_hints, scene_admission) {
        let raw = err.to_string();
        let (key, guidance) = format_refusal_guidance(&raw);
        let message = match &guidance {
            Some(hint) => format!("exact-core-link did not admit plan whole: {raw}; fix: {hint}"),
            None => format!("exact-core-link did not admit plan whole: {raw}"),
        };
        refusals.push(IosAdmissionRefusal {
            nodes: Vec::new(),
            key,
            message,
            guidance,
        });
    }

    refusals.is_empty().then_some(()).ok_or(refusals)
}

fn check_uikit_nodes(plan: &Plan, refusals: &mut Vec<IosAdmissionRefusal>) {
    // UIKit (`Host::Uikit`) does not present certain form controls, ARIA roles (`scene/tables/scene.json`),
    // or non-alertdialog popover roots/commands (`engine/core-plan/src/native_tables.rs`).
    // Refuse them at `exact check ios` before launch (`P11`, `P13`, `P15`).
    let mut alert_popover_targets = None;
    // A control already identified by the scene catalogue has more specific guidance.
    let catalogued: BTreeSet<_> = refusals
        .iter()
        .flat_map(|r| r.nodes.iter().copied())
        .collect();
    for (idx, node) in plan.nodes.iter().enumerate() {
        let node_id = NodesId(idx as u32);
        let role_binding = last_prop(plan, &node, PropId::AccessibilityRole);
        let mut refuse = |key: String, message: String, guidance: &str| {
            if let Some(r) = refusals.iter_mut().find(|r| r.key.as_ref() == Some(&key)) {
                if r.nodes.last() != Some(&node_id) {
                    r.nodes.push(node_id);
                }
            } else {
                refusals.push(IosAdmissionRefusal {
                    key: Some(key),
                    message,
                    guidance: Some(guidance.into()),
                    nodes: vec![node_id],
                });
            }
        };
        let control = node.node_type == NodeType::Control as u8;
        let mut control_refused_here = control && catalogued.contains(&node_id);
        if control && !control_refused_here {
            let has_value_or_start = last_prop(plan, &node, PropId::Value).is_some()
                || last_prop(plan, &node, PropId::Start).is_some();
            let is_switch = role_binding
                .as_ref()
                .is_some_and(|b| all_closed_words(plan, b, |r| r == "switch"));
            let role_hint = is_switch.then_some("switch");
            let mut bad_type: Option<String> = None;
            let type_ok = match last_prop(plan, &node, PropId::Type) {
                None => false,
                Some(tb) => all_closed_words(plan, &tb, |ty| {
                    let presented = ControlKind::from_parts(
                        NodeType::Control,
                        Some(ty),
                        role_hint,
                        has_value_or_start,
                    )
                    .and_then(|c| exact_scene::kind_of_schema(NodeType::Control, Some(c)))
                    .is_some_and(|k| k.presented(exact_scene::Host::Uikit));
                    if presented {
                        true
                    } else {
                        if bad_type.is_none() {
                            bad_type = Some(ty.to_owned());
                        }
                        false
                    }
                }),
            };
            if !type_ok {
                control_refused_here = true;
                let kind_name = if is_switch {
                    "Switch".to_owned()
                } else {
                    bad_type.unwrap_or_else(|| "checkbox".to_owned())
                };
                refuse(
                    format!("host.ios.unpresented-control.{kind_name}"),
                    format!("iOS (UIKit) does not yet present native `{kind_name}` form controls"),
                    "use a styled pressable toggle/control or target `macos` / `web`",
                );
            }
        }
        if !control_refused_here {
            if let Some(ref rb) = role_binding {
                let closed = exact_core_plan::closed_string_words(plan, rb, |raw| {
                    match exact_scene::Role::authored(raw) {
                        Ok(Some(role)) if !role.presented(exact_scene::Host::Uikit) => {
                            let name = role.name();
                            refuse(
                                format!("host.ios.unpresented-role.{name}"),
                                format!("iOS (UIKit) does not present `role=\"{name}\"` (see `scene/tables/scene.json`)"),
                                &format!("remove `role=\"{name}\"` or use a UIKit-presented role from `scene/tables/scene.json`"),
                            );
                        }
                        Ok(_) => {}
                        Err(err) => refuse(
                            "host.ios.invalid-role".into(),
                            format!("iOS (UIKit) refuses invalid `role=\"{raw}\"`: {err}"),
                            "use a valid UIKit-presented role from `scene/tables/scene.json`",
                        ),
                    }
                });
                if !closed {
                    refuse(
                        "host.ios.unproven-role".into(),
                        "iOS (UIKit) requires a closed set of known `role` values at admission".into(),
                        "use a literal or closed conditional of UIKit-presented roles from `scene/tables/scene.json`",
                    );
                }
            }
        }
        let has_popover = last_prop(plan, &node, PropId::Popover).is_some();
        let is_alertdialog = role_binding
            .as_ref()
            .is_some_and(|b| all_closed_words(plan, b, is_alertdialog_role));
        let unpresented_popover_root = uikit_refuses_popover_root(has_popover, is_alertdialog);
        let mut unpresented_popover_cmd = false;
        if let Some(cmd_b) = last_prop(plan, &node, PropId::Command) {
            let closed = exact_core_plan::closed_string_words(plan, &cmd_b, |cmd| {
                unpresented_popover_cmd |= is_popover_command(cmd);
            });
            if !closed {
                unpresented_popover_cmd = true;
            }
        }
        let unpresented_popover_target =
            if let Some(pt_b) = last_prop(plan, &node, PropId::Popovertarget) {
                let has_commandfor = last_prop(plan, &node, PropId::Commandfor).is_some();
                let action_is_hide = last_prop(plan, &node, PropId::Popovertargetaction)
                    .is_some_and(|b| all_closed_words(plan, &b, is_popover_hide_action));
                let targets = alert_popover_targets
                    .get_or_insert_with(|| collect_alertdialog_popover_targets(plan));
                let target_ok = node_scope(plan, node_id).is_some_and(|(b_root, b_arms)| {
                    all_closed_words(plan, &pt_b, |target| {
                        targets.iter().any(|(id, (r_root, r_arms))| {
                            id == target && *r_root == b_root && b_arms.ends_with(r_arms)
                        })
                    })
                });
                !uikit_admits_popover_close(has_commandfor, action_is_hide, target_ok)
            } else {
                false
            };
        if unpresented_popover_root || unpresented_popover_cmd || unpresented_popover_target {
            refuse(
                    "host.ios.unpresented-popover".into(),
                    "popover commands are not presented by UIKit".into(),
                    "use a `<dialog>` with `command=\"show-modal\"` / `\"close\"` or a native `<select>` menu",
                );
        }
    }
}

#[cfg(test)]
#[path = "admit_tests.rs"]
mod tests;
