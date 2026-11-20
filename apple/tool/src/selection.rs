use crate::Result;
use exact_engine_interim::Interim;
include!("../../link_table.rs");
macro_rules! presenter {
    (core) => {
        true
    };
    (request) => {
        false
    };
}
macro_rules! names {
    ($($name:ident => $field:ident [$catalogue:ident]),*) => {
        const NAMES: &[&str] = &[$(stringify!($name)),*];
        const PRESENTERS: &[bool] = &[$(presenter!($catalogue)),*];
    };
}
apple_links!(names);

pub(crate) struct CanvasSelection {
    pub drawers: Vec<String>,
    pub has_undrawn: bool,
}

pub(crate) fn canvas(plan: &exact_plan::Plan, app: &std::path::Path) -> Result<Vec<String>> {
    Ok(canvas_selection(plan, app, false)?.drawers)
}

pub(crate) fn resident_canvas(
    plan: &exact_plan::Plan,
    app: &std::path::Path,
) -> Result<CanvasSelection> {
    canvas_selection(plan, app, true)
}

/// A Canvas surface is 2D when the app data source registers its name.
fn canvas_selection(
    plan: &exact_plan::Plan,
    app: &std::path::Path,
    resident: bool,
) -> Result<CanvasSelection> {
    let mut names = std::collections::BTreeSet::new();
    let mut surfaces = Vec::new();
    for (site, node) in plan.nodes.iter().enumerate() {
        if node.node_type != exact_kernel::NodeType::Canvas as u8 {
            continue;
        }
        let surface = node.surface.ok_or_else(|| {
            format!("UIKit cannot present Canvas without a surface on plan node {site}; name a registered drawer")
        })?;
        let name = plan.str(plan.surface(surface).name);
        if !resident {
            check_canvas_colour(plan, node, site, name)?;
        }
        surfaces.push((site, node, name));
        names.insert(name);
    }
    if names.is_empty() {
        return Ok(CanvasSelection {
            drawers: Vec::new(),
            has_undrawn: false,
        });
    }
    let refuse = |why: &str| format!("UIKit cannot present Canvas {names:?}: {why}");
    let worker = exact_engine_carrier::built_drawing(app).map_err(|error| refuse(&error))?;
    let output = std::process::Command::new(worker)
        .current_dir(app)
        .arg("--drawers")
        .output()
        .map_err(|error| refuse(&error.to_string()))?;
    if !output.status.success() {
        return Err(refuse(&String::from_utf8_lossy(&output.stderr)).into());
    }
    let drawers: Vec<(String, usize)> =
        serde_json::from_slice(&output.stdout).map_err(|error| {
            refuse(&format!(
                "the data module supplied an invalid drawer roster: {error}"
            ))
        })?;
    let drawers: std::collections::BTreeSet<_> =
        drawers.iter().map(|(name, _)| name.as_str()).collect();
    let selected: Vec<_> = names
        .intersection(&drawers)
        .map(|name| (*name).to_owned())
        .collect();
    let missing: Vec<_> = names.difference(&drawers).copied().collect();
    let has_undrawn = !missing.is_empty();
    let scene = scene_table();
    let fallback = scene["kinds"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == "Canvas")
        .and_then(|row| row["uikit_gpu_children_only"]["diagnostic"].as_str());
    if has_undrawn && (!resident || selected.is_empty() || fallback.is_none()) {
        return Err(format!("UIKit cannot present Canvas surfaces {missing:?}; register each drawer in canvas_surfaces").into());
    }
    if resident {
        for (site, node, name) in surfaces
            .iter()
            .copied()
            .filter(|(_, _, name)| drawers.contains(name))
        {
            check_canvas_colour(plan, node, site, name)?;
        }
        if let Some(diagnostic) = fallback {
            for (site, _, name) in surfaces
                .into_iter()
                .filter(|(_, _, name)| !drawers.contains(name))
            {
                eprintln!("UIKit plan node {site}, GPU surface `{name}`: {diagnostic}");
            }
        }
    }
    Ok(CanvasSelection {
        drawers: selected,
        has_undrawn,
    })
}

fn check_canvas_colour(
    plan: &exact_plan::Plan,
    node: exact_plan::NodesRow,
    site: usize,
    name: &str,
) -> Result<()> {
    if let Some(binding) = node
        .bindings
        .iter()
        .map(|id| plan.binding(id))
        .find(|binding| {
            binding.kind == exact_plan::BindingKind::Prop
                && binding.id == exact_kernel::PropId::ColorSpace as u16
        })
    {
        use exact_plan::{Opcode, StrId};
        let bytes = plan.read_code(plan.code(binding.expr)).0;
        let colour = match bytes {
            [op, index @ .., ret]
                if *op == Opcode::Str as u8 && index.len() == 4 && *ret == Opcode::Return as u8 =>
            {
                plan.str(StrId(u32::from_le_bytes(index.try_into().unwrap())))
            }
            _ => "computed",
        };
        if colour != "srgb" {
            return Err(format!("UIKit cannot present Canvas plan node {site} (surface `{name}`): color-space `{colour}`; use `srgb`").into());
        }
    }
    Ok(())
}

pub fn swift(bytes: &[u8]) -> Result<(String, String)> {
    Ok(swift_registry(bytes)?.0)
}

pub(crate) fn swift_registry(bytes: &[u8]) -> Result<((String, String), bool)> {
    let required = Interim::required_links(bytes)?;
    macro_rules! select {
        ($($name:ident => $field:ident [$catalogue:ident]),*) => { vec![$(if required.$field.is_some() { Some(stringify!($name)) } else { None }),*] };
    }
    let selected: Vec<_> = apple_links!(select).into_iter().flatten().collect();
    let sources = emit(
        &selected,
        accessibility(&exact_plan::Plan::decode(bytes).map_err(|e| e.to_string())?),
    )?;
    Ok((sources, required.router.is_some()))
}
fn emit(selected: &[&str], accessible: bool) -> Result<(String, String)> {
    let mut header = "void *exact_links_create(void);\n".to_string();
    let mut swift =
        "import UIKit\nfunc appLinks() -> UnsafeMutableRawPointer {\n    let links = exact_links_create()!\n"
            .to_string();
    let mut receipts = false;
    for name in selected {
        let Some(index) = NAMES.iter().position(|known| known == name) else {
            return Err(format!("unknown link {name}; extend apple/link_table.rs").into());
        };
        receipts |= PRESENTERS[index];
        header += &format!("void exact_links_{name}(void *);\n");
        swift += &format!("    exact_links_{name}(links)\n");
    }
    if accessible {
        // Protocol links preserve the publisher; presenter links choose receipts.
        let publisher = if receipts { "receipts" } else { "walk" };
        header += &format!("void exact_links_accessibility_{publisher}(void *);\n");
        swift += &format!("    exact_links_accessibility_{publisher}(links)\n");
    }
    swift += "    return links\n}\n";
    if !selected.contains(&"router") {
        swift += "extension SessionView { func presentEntries() throws {} }\n";
    }
    Ok((header, swift))
}
#[cfg(test)]
#[path = "selection_tests.rs"]
mod tests;

/// Multiple tab roots and authored hints select the native scene catalogue.
pub fn native_hints(plan: &exact_plan::Plan) -> bool {
    plan.routes
        .iter()
        .filter(|route| route.tab)
        .nth(1)
        .is_some()
        || authored_native_hints(plan)
}

fn authored_native_hints(plan: &exact_plan::Plan) -> bool {
    let scene: serde_json::Value =
        serde_json::from_str(include_str!("../../../scene/tables/scene.json")).unwrap();
    let kernel: serde_json::Value =
        serde_json::from_str(include_str!("../../../kernel/tables/schema.json")).unwrap();
    plan.bindings.iter().any(|b| match b.kind {
        exact_plan::BindingKind::Prop => kernel["props"].as_array().unwrap().iter().any(|p| {
            p["id"] == b.id
                && scene["native_props"]
                    .as_array()
                    .unwrap()
                    .contains(&p["name"])
        }),
        exact_plan::BindingKind::Style => kernel["styles"].as_array().unwrap().iter().any(|p| {
            p["bit"] == b.id
                && scene["native_style_groups"][p["field"].as_str().unwrap()] == "fields"
        }),
    })
}
/// Authored appearance is a separate Swift source, absent from a plan that uses none.
pub fn appearance(plan: &exact_plan::Plan) -> bool {
    selects_style(plan, |style, field| {
        style["layout"] != true
            || field.starts_with("border_")
            || ["overflow_x", "overflow_y"].contains(&field)
    })
}

pub(crate) fn emits_paint(plan: &exact_plan::Plan) -> bool {
    selects_style(plan, |_, field| {
        field == "background_color" || field.starts_with("border_")
    })
}

fn selects_style(
    plan: &exact_plan::Plan,
    selects: impl Fn(&serde_json::Value, &str) -> bool,
) -> bool {
    let schema: serde_json::Value =
        serde_json::from_str(include_str!("../../../kernel/tables/schema.json"))
            .expect("kernel schema");
    plan.bindings.iter().any(|b| {
        b.kind == exact_plan::BindingKind::Style
            && schema["styles"].as_array().unwrap().iter().any(|s| {
                let field = s["field"].as_str().unwrap();
                s["bit"].as_u64() == Some(u64::from(b.id)) && selects(s, field)
            })
    })
}

/// A dynamic role can produce a heading; the property id comes from the kernel table.
pub fn heading(plan: &exact_plan::Plan) -> bool {
    let schema: serde_json::Value =
        serde_json::from_str(include_str!("../../../kernel/tables/schema.json"))
            .expect("kernel schema");
    let role = schema["props"]
        .as_array()
        .expect("props")
        .iter()
        .find(|p| p["name"] == "accessibilityRole")
        .expect("role property")["id"]
        .as_u64()
        .unwrap();
    plan.bindings
        .iter()
        .any(|b| b.kind == exact_plan::BindingKind::Prop && u64::from(b.id) == role)
}

/// The currently admitted native kinds select their own Swift sources from the scene table.
pub fn native(plan: &exact_plan::Plan, kind: &str) -> bool {
    let scene: serde_json::Value =
        serde_json::from_str(include_str!("../../../scene/tables/scene.json"))
            .expect("scene schema");
    let kernel: serde_json::Value =
        serde_json::from_str(include_str!("../../../kernel/tables/schema.json"))
            .expect("kernel schema");
    scene["kinds"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["name"] == kind)
        .flat_map(|r| r["from"].as_array().unwrap())
        .any(|from| {
            let name = from.as_str().unwrap().split(':').next().unwrap();
            kernel["nodeTypes"].as_array().unwrap().iter().any(|n| {
                n["name"] == name
                    && plan
                        .nodes
                        .iter()
                        .any(|p| Some(u64::from(p.node_type)) == n["id"].as_u64())
            })
        })
}

fn scene_table() -> serde_json::Value {
    serde_json::from_str(include_str!("../../../scene/tables/scene.json")).expect("scene schema")
}

pub(crate) fn kind_refusals(plan: &exact_plan::Plan, draws: bool) -> Vec<String> {
    let scene = scene_table();
    scene["kinds"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|row| {
            let reason = row["uikit_refusal"].as_str()?;
            if draws && row["uikit_drawer"] == true {
                return None;
            }
            native(plan, row["name"].as_str().unwrap()).then(|| reason.to_owned())
        })
        .collect()
}

fn has_heading(plan: &exact_plan::Plan, n: &exact_plan::NodesRow) -> bool {
    n.bindings.iter().map(|id| plan.binding(id)).any(|b| {
        b.kind == exact_plan::BindingKind::Prop
            && u32::from(b.id) == exact_scene::UIKIT_HEADING_PROPERTY
    })
}
/// Translation styles select the styled measurement and presentation link.
pub fn text_styles(plan: &exact_plan::Plan) -> bool {
    plan.nodes.iter().any(|n| {
        n.bindings.iter().map(|id| plan.binding(id)).any(|b| {
            b.kind == exact_plan::BindingKind::Style
                && exact_scene_images::uikit_style(b.id.into())
                    .is_some_and(|r| r.3 && !(r.2 && !b.written && has_heading(plan, &n)))
        })
    })
}
/// Every unsupported authored style is refused before a platform revision is applied.
pub fn style_refusals(plan: &exact_plan::Plan) -> Vec<(u32, &'static str)> {
    let vectors = vector_sites(plan);
    plan.nodes
        .iter()
        .enumerate()
        .filter(|(i, _)| !vectors.contains(&(*i as u32)))
        .flat_map(|(i, n)| {
            n.bindings
                .iter()
                .map(|id| plan.binding(id))
                .filter(|b| b.kind == exact_plan::BindingKind::Style)
                .filter_map(move |b| {
                    let (name, carried, heading_only, _) =
                        exact_scene_images::uikit_style(b.id.into())
                            .expect("a plan style has a kernel row");
                    let carried =
                        carried || exact_scene::uikit_style(b.id.into()).is_some_and(|r| r.1);
                    (!carried && !(heading_only && has_heading(plan, &n)))
                        .then_some((i as u32, name))
                })
        })
        .collect()
}

/// A list's window and edges read the offset UIKit's scroll views report (LLP 1172.005 E2):
/// an app with no list carries no report.
pub fn reports(plan: &exact_plan::Plan) -> bool {
    let kernel: serde_json::Value =
        serde_json::from_str(include_str!("../../../kernel/tables/schema.json"))
            .expect("kernel schema");
    let list = kernel["nodeTypes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["name"] == "List")
        .expect("list row")["id"]
        .as_u64();
    plan.nodes
        .iter()
        .any(|n| Some(u64::from(n.node_type)) == list)
}
/// A timer needs the session clock's wake. The development host carries it unarmed: its
/// session clock is a seek clock that only `clock` moves.
pub fn clock(plan: &exact_plan::Plan) -> bool {
    !plan.timers.is_empty()
}
/// An image below a pressable control must pass the hit to that control.
pub(crate) fn image_control_hit(plan: &exact_plan::Plan) -> bool {
    use exact_kernel::NodeType;
    plan.nodes
        .iter()
        .filter(|node| node.node_type == NodeType::Image as u8)
        .any(|image| {
            std::iter::successors(image.parent, |parent| plan.node(*parent).parent).any(|parent| {
                let node_type = plan.node(parent).node_type;
                node_type == NodeType::Control as u8 || node_type == NodeType::Pressable as u8
            })
        })
}

/// Optional native image roots are absent from an app that selects no image.
pub fn image_roots(symbols: &str) -> Vec<&'static str> {
    [
        "SceneImageView",
        "ImageLoader",
        "exact_images_create",
        "exact_images_snapshot_source",
    ]
    .into_iter()
    .filter(|name| symbols.contains(name))
    .collect()
}

/// An accessibility role or state selects the accessibility presenter and the reader of state
/// (LLP 1172.023.000 R11): a binding of a state prop, or a role binding whose code
/// names a role the table presents with that source. A role computed from data, which the
/// build cannot read, selects it too.
pub fn accessibility(plan: &exact_plan::Plan) -> bool {
    accessibility_rows(plan, None)
}

pub(crate) fn landmarks(plan: &exact_plan::Plan) -> bool {
    accessibility_rows(plan, Some("LANDMARKS"))
}

fn accessibility_rows(plan: &exact_plan::Plan, flag: Option<&str>) -> bool {
    let scene: serde_json::Value =
        serde_json::from_str(include_str!("../../../scene/tables/scene.json"))
            .expect("scene schema");
    let kernel: serde_json::Value =
        serde_json::from_str(include_str!("../../../kernel/tables/schema.json"))
            .expect("kernel schema");
    let id = |name: &str| {
        kernel["props"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"] == name)
            .and_then(|p| p["id"].as_u64())
    };
    let rows = |key: &str| scene[key].as_array().unwrap().clone();
    let props: Vec<u64> = rows("states")
        .iter()
        .filter(|_| flag.is_none())
        .filter_map(|s| s["prop"].as_str().and_then(id))
        .collect();
    let role = id("accessibilityRole").expect("role property");
    let mut names = vec![];
    for r in rows("roles")
        .iter()
        .filter(|r| r["uikit"]["feature"] == "accessibility")
        .filter(|r| flag.is_none_or(|flag| r["uikit"]["swift_flag"] == flag))
    {
        names.push(r["name"].as_str().unwrap().to_string());
        names.extend(
            r["aliases"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|a| a.as_str().unwrap().to_string()),
        );
    }
    plan.bindings
        .iter()
        .filter(|b| b.kind == exact_plan::BindingKind::Prop)
        .any(|b| {
            props.contains(&u64::from(b.id))
                || (!names.is_empty()
                    && u64::from(b.id) == role
                    && names_role(plan, b.expr, &names))
        })
}

/// Whether a role binding's code can name one of `roles`: a string it pushes has one as a
/// token, or it reads anything but constants.
fn names_role(plan: &exact_plan::Plan, code: exact_plan::Code, roles: &[String]) -> bool {
    use exact_plan::{Opcode, Operand};
    let bytes = &plan.code[code.offset as usize..(code.offset + code.len) as usize];
    let mut at = 0;
    while at < bytes.len() {
        let Some(op) = Opcode::from_wire(bytes[at]) else {
            return true;
        };
        at += 1;
        for operand in op.operands() {
            let width = match operand {
                Operand::U8 | Operand::Enum(_) => 1,
                Operand::U16 => 2,
                Operand::U32 | Operand::Str | Operand::Idx(_) => 4,
                Operand::F64 => 8,
            };
            if let (Operand::Str, Some(word)) = (operand, bytes.get(at..at + 4)) {
                let text = plan.str(exact_plan::StrId(u32::from_le_bytes(
                    word.try_into().unwrap(),
                )));
                if text
                    .split_ascii_whitespace()
                    .any(|t| roles.iter().any(|r| r.eq_ignore_ascii_case(t)))
                {
                    return true;
                }
            }
            at += width;
        }
        if !matches!(
            op,
            Opcode::Str | Opcode::Number | Opcode::Bool | Opcode::Return
        ) {
            return true;
        }
    }
    false
}

/// Optional typography fields select a separate catalogue; unused styles change no core records.
pub fn typography(plan: &exact_plan::Plan) -> bool {
    let table: serde_json::Value =
        serde_json::from_str(include_str!("../../../scene/tables/scene.json"))
            .expect("scene schema");
    plan.nodes.iter().any(|n| {
        n.bindings.iter().map(|id| plan.binding(id)).any(|b| {
            b.kind == exact_plan::BindingKind::Style
                && exact_scene::uikit_style(b.id.into()).is_some_and(|r| {
                    !(r.2 && !b.written && has_heading(plan, &n))
                        && table["uikit_styles"]["typography"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .any(|name| name == r.0)
                })
        })
    })
}

/// Native dialogs and invokers select their own presentation and input adapter.
pub fn alerts(plan: &exact_plan::Plan) -> bool {
    let kernel: serde_json::Value =
        serde_json::from_str(include_str!("../../../kernel/tables/schema.json")).unwrap();
    plan.bindings.iter().any(|b| {
        b.kind == exact_plan::BindingKind::Prop
            && kernel["props"].as_array().unwrap().iter().any(|p| {
                p["id"] == b.id
                    && match p["name"].as_str().unwrap() {
                        "commandfor" | "popovertarget" | "popover" => true,
                        "semanticTag" => names_role(plan, b.expr, &["dialog".into()]),
                        "accessibilityRole" => names_role(plan, b.expr, &["alertdialog".into()]),
                        _ => false,
                    }
            })
    })
}

fn native_style_group(plan: &exact_plan::Plan, group: &str) -> bool {
    let scene: serde_json::Value =
        serde_json::from_str(include_str!("../../../scene/tables/scene.json")).unwrap();
    plan.bindings.iter().any(|b| {
        b.kind == exact_plan::BindingKind::Style
            && exact_scene::uikit_style(b.id.into())
                .is_some_and(|r| scene["native_style_groups"][r.0] == group)
    })
}
pub(crate) fn colour_scopes(plan: &exact_plan::Plan) -> bool {
    native_style_group(plan, "colour_scope")
}
pub fn snap(plan: &exact_plan::Plan) -> bool {
    native_style_group(plan, "snap")
}
pub fn visual_effects(plan: &exact_plan::Plan) -> bool {
    native_style_group(plan, "effects") || {
        let kernel: serde_json::Value =
            serde_json::from_str(include_str!("../../../kernel/tables/schema.json")).unwrap();
        let id = kernel["props"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"] == "disabledStyled")
            .unwrap()["id"]
            .as_u64()
            .unwrap();
        plan.bindings
            .iter()
            .any(|b| b.kind == exact_plan::BindingKind::Prop && u64::from(b.id) == id)
    }
}
pub fn appearance_effects(plan: &exact_plan::Plan) -> bool {
    visual_effects(plan) || snap(plan)
}

fn native_property(plan: &exact_plan::Plan, names: &[&str]) -> bool {
    let kernel: serde_json::Value =
        serde_json::from_str(include_str!("../../../kernel/tables/schema.json")).unwrap();
    plan.bindings.iter().any(|b| {
        b.kind == exact_plan::BindingKind::Prop
            && kernel["props"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["id"] == b.id && names.contains(&p["name"].as_str().unwrap()))
    })
}
pub fn navigation_chrome(plan: &exact_plan::Plan) -> bool {
    plan.router.is_some()
        && (native_property(plan, &["navigationBar", "navigationScroll", "viewportFit"])
            || plan
                .handlers
                .iter()
                .any(|h| h.event == exact_plan::EventKind::Navigate))
}
pub fn hrefs(plan: &exact_plan::Plan) -> bool {
    native_property(plan, &["href"])
}
pub fn viewport(plan: &exact_plan::Plan) -> bool {
    native_property(plan, &["viewportFit"])
}
/// SVG admission belongs to the build-time lowering, including every descendant's bindings.
pub fn vector_sites(plan: &exact_plan::Plan) -> std::collections::BTreeSet<u32> {
    let (records, _) = exact_vector::lower::lower_plan(plan, None);
    let roots: std::collections::BTreeSet<_> = records.iter().map(|r| r.site).collect();
    (0..plan.nodes.len() as u32)
        .filter(|id| {
            let mut at = Some(exact_plan::NodesId(*id));
            while let Some(id) = at {
                if roots.contains(&id.0) {
                    return true;
                };
                at = plan.node(id).parent;
            }
            false
        })
        .collect()
}
