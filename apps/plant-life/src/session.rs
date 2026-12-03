//! Host-neutral Exact Contract UI session over `exactSurface("world")` and
//! `postMessage(text, "world")`: compiles and bakes a `.contract` file, boots
//! [`exact_runner::Runner`] with [`exact_kernel::Kernel`], lays out the UI tree,
//! and projects paintable nodes for the platform view host.
#![forbid(unsafe_code)]

use exact_kernel::{
    Color, Dimension, Kernel, NodeType, Offer, PointerEvents, PropId, TextMeasurer, ViewId,
};
use exact_plan::{EventKind, Value};
use exact_runner::{DataError, DataSource, Event, Runner};

struct NoData;

impl DataSource for NoData {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.to_string()))
    }
    fn ready(&self) -> bool {
        false
    }
}

/// Visual role of one laid-out Contract UI node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaintKind {
    Canvas,
    Box,
    Button,
    Text,
}

/// Resolved paint & layout properties of one live Contract node in root points.
#[derive(Clone, Debug, PartialEq)]
pub struct PaintNode {
    pub id: ViewId,
    pub kind: PaintKind,
    pub frame: [f32; 4],
    pub bg: Option<[f32; 4]>,
    pub border_color: Option<[f32; 4]>,
    pub border_width: f32,
    pub radius: f32,
    pub opacity: f32,
    pub pointer_events_none: bool,
    pub test_id: Option<String>,
    pub text: Option<String>,
    pub text_color: [f32; 4],
    pub font_size: f32,
    pub font_weight: u16,
    pub tabular_nums: bool,
}

fn color_rgba(c: Color) -> [f32; 4] {
    let v = c.0;
    let r = ((v >> 24) & 0xff) as f32 / 255.0;
    let g = ((v >> 16) & 0xff) as f32 / 255.0;
    let b = ((v >> 8) & 0xff) as f32 / 255.0;
    let a = (v & 0xff) as f32 / 255.0;
    [r, g, b, a]
}

fn dimension_points(dim: &Dimension) -> f32 {
    match dim {
        Dimension::Points(v) => *v,
        _ => 0.0,
    }
}

/// Live Exact Contract session bound to one named game surface (`"world"`).
pub struct ContractSession {
    runner: Runner<NoData>,
    viewport: [f32; 2],
}

impl ContractSession {
    /// Compiles and bakes `source` and boots the Contract runner with `measurer`.
    pub fn boot(
        source: &str,
        measurer: Box<dyn TextMeasurer>,
        viewport: [f32; 2],
    ) -> Result<Self, String> {
        let compiled = contract::compile(source).map_err(|e| format!("contract compile: {e}"))?;
        let baked = contract::bake(compiled, NoData).map_err(|e| format!("contract bake: {e}"))?;
        let kernel = Kernel::new(measurer);
        let mut runner = Runner::boot(baked, NoData, kernel, Default::default(), "/")
            .map_err(|e| format!("contract boot: {e:?}"))?;
        // Drain any boot-time commands.
        let _ = runner.take_commands();
        Ok(Self { runner, viewport })
    }

    /// Updates the viewport logical size in points.
    pub fn set_viewport(&mut self, width: f32, height: f32) {
        self.viewport = [width.max(1.0), height.max(1.0)];
    }

    /// Updates `exactSurface("world")` with a new plain JSON record from the game.
    /// Returns `true` if a Contract commit changed UI state.
    pub fn set_world_record(&mut self, json: &str) -> Result<bool, String> {
        self.runner
            .set_surface_record("world", Some(json))
            .map(|receipt| receipt.is_some())
            .map_err(|e| format!("surface record refused: {e:?}"))
    }

    /// Dispatches a press on `view_id` and returns every `postMessage(text, "world")`
    /// command emitted by the accepted Contract turn, in order.
    pub fn press(&mut self, view_id: ViewId) -> Result<Vec<String>, String> {
        self.runner
            .dispatch(view_id, Event::Press)
            .map_err(|e| format!("press dispatch refused: {e:?}"))?;
        let mut posts = Vec::new();
        for cmd in self.runner.take_commands() {
            if cmd.name == "postMessage" && cmd.args.len() == 2 {
                let target = cmd.args[1].as_str();
                if target == Some("world") {
                    if let Some(text) = cmd.args[0].as_str() {
                        posts.push(text.to_string());
                    }
                }
            }
        }
        Ok(posts)
    }

    /// Lays out the current Contract view tree for the viewport and returns
    /// every visible paint node in front-to-back paint order (bottom first).
    pub fn layout(&mut self) -> Result<Vec<PaintNode>, String> {
        let [w, h] = self.viewport;
        let offer = Offer::definite(w, h);
        let roots = self.runner.roots();
        for &root in &roots {
            self.runner
                .kernel_mut()
                .compute_layout(root, offer)
                .map_err(|e| format!("layout failed: {e:?}"))?;
        }
        let mut out = Vec::new();
        for root in roots {
            self.collect_node(root, false, &mut out);
        }
        Ok(out)
    }

    fn collect_node(&self, id: ViewId, ancestor_pe_none: bool, out: &mut Vec<PaintNode>) {
        let kernel = self.runner.kernel();
        let Some(node) = kernel.node(id) else {
            return;
        };
        let handlers = self.runner.handlers_of(id);
        let has_press = handlers.contains(&EventKind::Press);
        let kind = match node.node_type {
            NodeType::Canvas => PaintKind::Canvas,
            NodeType::Text => PaintKind::Text,
            NodeType::Pressable | NodeType::Control => PaintKind::Button,
            _ if has_press => PaintKind::Button,
            _ => PaintKind::Box,
        };
        let pe_none = match node.style.pointer_events {
            PointerEvents::None => true,
            PointerEvents::Auto => {
                // Canvas root itself passes pointer events through to the 3D world.
                kind == PaintKind::Canvas
                    || (ancestor_pe_none && node.style.background_color.is_none() && !has_press)
            }
            _ => false,
        };

        let bg = node
            .style
            .background_color
            .map(|c| color_rgba(c.resolve(true)))
            .filter(|c| c[3] > 0.001);

        let border_width = node
            .style
            .border_width_top
            .max(node.style.border_width_left)
            .max(node.style.border_width_right)
            .max(node.style.border_width_bottom);
        let border_color = if border_width > 0.0 {
            node.style
                .border_color_top
                .or(node.style.border_color_left)
                .map(|c| color_rgba(c.resolve(true)))
                .filter(|c| c[3] > 0.001)
        } else {
            None
        };
        let radius = dimension_points(&node.style.border_radius_top_left);
        let opacity = if node.style.opacity.is_finite() {
            node.style.opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };

        let text_style = node.text_style();
        let text_color = color_rgba(node.text_color().resolve(true));
        let text = if kind == PaintKind::Text {
            let runs = node.text_runs();
            let mut s = String::new();
            for run in runs {
                s.push_str(&run.text);
            }
            if s.is_empty() {
                node.props.str(PropId::Text).map(str::to_string)
            } else {
                Some(s)
            }
        } else {
            None
        };
        let test_id = node.props.str(PropId::TestId).map(str::to_string);

        let frame = [
            node.frame.x,
            node.frame.y,
            node.frame.width,
            node.frame.height,
        ];
        // `FontVariantNumeric::TABULAR_NUMS` is bit 2 (or non-zero tabular bit).
        let tabular_nums = text_style.font_variant_numeric != 0;

        out.push(PaintNode {
            id,
            kind,
            frame,
            bg,
            border_color,
            border_width,
            radius,
            opacity,
            pointer_events_none: pe_none,
            test_id,
            text,
            text_color,
            font_size: text_style.font_size.max(8.0),
            font_weight: text_style.font_weight,
            tabular_nums,
        });

        let children = node.children();
        for child in children {
            self.collect_node(child, pe_none, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exact_game_core::{data, Inbound, InputEvent, InputKind, Player, Sim};
    use exact_game_plant_life::contract_hud::{hud_json_from_sim, ContractWindowed, SAY};
    use exact_game_plant_life::{Args, IDENTITY, SEED};
    use exact_kernel::MonospaceMeasurer;

    const APP_CONTRACT: &str = include_str!("../app.contract");

    fn find_by_test_id<'a>(nodes: &'a [PaintNode], id: &str) -> &'a PaintNode {
        nodes
            .iter()
            .find(|n| n.test_id.as_deref() == Some(id))
            .unwrap_or_else(|| panic!("missing testId={id}"))
    }

    #[test]
    fn full_round_trip_contract_ui_drives_plant_life_simulation() {
        let mut sim = Sim::new::<ContractWindowed>(Args::default(), SEED, IDENTITY)
            .expect("plant-life sim boots");
        sim.step(1);

        let mut ui = ContractSession::boot(
            APP_CONTRACT,
            Box::new(MonospaceMeasurer::default()),
            [1200.0, 760.0],
        )
        .expect("app.contract compiles, bakes, and boots");

        // Push initial world snapshot into exactSurface("world").
        let json = hud_json_from_sim(&sim, "");
        assert!(ui.set_world_record(&json).unwrap());

        let nodes = ui.layout().unwrap();
        assert_eq!(
            find_by_test_id(&nodes, "coins").text.as_deref(),
            Some("20c")
        );
        assert!(nodes
            .iter()
            .all(|n| n.test_id.as_deref() != Some("panel-shop")));

        // Click the Contract "Shop" tab button (pure Contract state transition).
        let shop_tab = find_by_test_id(&nodes, "tab-shop").id;
        let posts = ui.press(shop_tab).unwrap();
        assert!(posts.is_empty(), "opening Shop is pure Contract UI state");

        let nodes = ui.layout().unwrap();
        let shop_panel = find_by_test_id(&nodes, "panel-shop");
        let action_bar = find_by_test_id(&nodes, "action-bar");
        let panel_tabs = find_by_test_id(&nodes, "panel-tabs");
        println!(
            "status={:?} shop={:?} action={:?} tabs={:?}",
            find_by_test_id(&nodes, "status-bar").frame,
            shop_panel.frame,
            action_bar.frame,
            panel_tabs.frame
        );
        assert!(shop_panel.frame[2] >= 390.0 && shop_panel.frame[3] > 200.0);
        // Ensure Shop drawer never collides with the bottom panel-tabs bar!
        assert!(
            shop_panel.frame[1] + shop_panel.frame[3] <= panel_tabs.frame[1] - 6.0,
            "shop drawer bottom ({}) overlaps panel tabs top ({})",
            shop_panel.frame[1] + shop_panel.frame[3],
            panel_tabs.frame[1]
        );

        // Click "Buy" on Carrot (kind 0) -> emits postMessage("buy 0", "world").
        let buy_carrot = find_by_test_id(&nodes, "buy-0").id;
        let posts = ui.press(buy_carrot).unwrap();
        assert_eq!(posts, vec!["buy 0"]);

        // Deliver the Contract postMessage command to the game simulation.
        for cmd in posts {
            sim.input(InputEvent {
                at: sim.tick(),
                player: Player(0),
                kind: InputKind::Message(Inbound {
                    topic: SAY.into(),
                    payload: data::encode(&cmd),
                }),
            })
            .unwrap();
        }
        sim.step(1);

        // Push updated game snapshot back into Contract UI -> verify coins dropped 20c -> 10c!
        let json2 = hud_json_from_sim(&sim, "Bought Carrot seed (-10c)");
        assert!(ui.set_world_record(&json2).unwrap());
        let nodes = ui.layout().unwrap();
        assert_eq!(
            find_by_test_id(&nodes, "coins").text.as_deref(),
            Some("10c")
        );
        assert_eq!(
            find_by_test_id(&nodes, "held").text.as_deref(),
            Some("Held: Carrot (2)")
        );

        // Click "Look" button -> emits postMessage("look next", "world") -> switches look preset!
        let look_btn = find_by_test_id(&nodes, "btn-look").id;
        let posts = ui.press(look_btn).unwrap();
        assert_eq!(posts, vec!["look next"]);
        sim.input(InputEvent {
            at: sim.tick(),
            player: Player(0),
            kind: InputKind::Message(Inbound {
                topic: SAY.into(),
                payload: data::encode(&posts[0]),
            }),
        })
        .unwrap();
        sim.step(1);
        let json3 = hud_json_from_sim(&sim, "");
        ui.set_world_record(&json3).unwrap();
        let nodes = ui.layout().unwrap();
        assert!(
            nodes
                .iter()
                .any(|n| n.text.as_deref() == Some("Look: Golden hour")),
            "Contract UI reflects new visual look preset from game"
        );

        // Switch Shop to Page 2 (Rare & Mythical) and verify Apple (kind 7) appears cleanly.
        let p2 = find_by_test_id(&nodes, "shop-page-1").id;
        assert!(ui.press(p2).unwrap().is_empty());
        let nodes = ui.layout().unwrap();
        assert!(find_by_test_id(&nodes, "buy-7").frame[3] > 16.0);

        // Open Bag, Market, and Garden panels and verify none overlap the bottom tab bar.
        for (tab_id, panel_id) in [
            ("tab-bag", "panel-bag"),
            ("tab-market", "panel-market"),
            ("tab-garden", "panel-garden"),
        ] {
            let tab = find_by_test_id(&ui.layout().unwrap(), tab_id).id;
            assert!(ui.press(tab).unwrap().is_empty());
            let nodes = ui.layout().unwrap();
            let panel = find_by_test_id(&nodes, panel_id);
            let tabs = find_by_test_id(&nodes, "panel-tabs");
            assert!(
                panel.frame[1] + panel.frame[3] <= tabs.frame[1] - 6.0,
                "{panel_id} bottom ({}) overlaps tabs top ({})",
                panel.frame[1] + panel.frame[3],
                tabs.frame[1]
            );
        }
    }
}
