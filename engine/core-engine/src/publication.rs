use super::*;
use exact_core::scene_delta::TextNode;
use exact_core::scene_names::{HostRow, NodeNumbers};
use exact_core::{style_ir::Direction, SlotId};
use exact_core_plan::Site;
use exact_kernel::{ControlKind, NodeType, PropId, PropList, TextAlign};
use exact_scene::{ClipRect, Font, Item, Kind, Node, Tables, Text, TextColour, TextStyle};
use std::collections::BTreeMap;

pub(super) struct Sites<'p> {
    authored: Vec<(Kind, Site<'p>)>,
    pub roots: Vec<SlotId>,
    region: Option<(Kind, Site<'p>)>,
    #[cfg(exact_native)]
    navigation: bool,
}

pub(super) fn side<R: exact_scene::Side>(sides: &mut exact_scene::Sides, row: R) {
    insert(sides, row, String::new())
}
pub(super) fn insert<R: exact_scene::Side>(sides: &mut exact_scene::Sides, row: R, text: String) {
    R::of_mut(sides).insert(row.key(), (row, text));
}

impl<'p> Sites<'p> {
    pub fn new(plan: &'p Plan, _uses: &exact_core_plan::Counts) -> Result<Self, String> {
        let mut authored = Vec::new();
        let mut roots = Vec::new();
        for s in exact_core_plan::sites(plan) {
            let ty = NodeType::from_wire(s.node_type).ok_or("unknown node type")?;
            let mut props = PropList::new();
            if let Some(control) = s.control {
                props.set(PropId::Type, control.into());
            }
            if s.root {
                roots.push(SlotId::initial(authored.len() as u32));
            }
            let kind = exact_scene::kind_of(ty, ControlKind::of(ty, &props))
                .ok_or("unmapped node type")?;
            authored.push((kind, s));
        }
        let text = Site {
            node_type: NodeType::Text as u8,
            ..Site::default()
        };
        #[cfg(exact_native)]
        let chrome = [
            "prop.navigationKey",
            "prop.navigationBar",
            "prop.navigationScroll",
        ];
        Ok(Self {
            authored,
            roots,
            region: (!plan.regions.is_empty()).then_some((Kind::Text, text)),
            #[cfg(exact_native)]
            navigation: chrome.iter().any(|key| _uses.contains_key(*key)),
        })
    }
    pub(super) fn site(&self, id: SlotId) -> Option<(Kind, Site<'p>)> {
        self.authored.get(id.slot as usize).copied().or(self.region)
    }

    pub(super) fn project(
        &self,
        core: &exact_core::CoreSession,
        entries: &routing::Entries,
        numbers: &mut NodeNumbers,
    ) -> Result<Projection, String> {
        let reader = core.reader();
        let mut tables = Tables {
            roots: numbers.numbers(self.roots.iter().copied()).map_err(fault)?,
            ..Tables::default()
        };
        let mut at = BTreeMap::new();
        tables.sides.entries.clone_from(&entries.rows);
        #[cfg(exact_native)]
        let mut navigation = self.navigation.then(crate::native::Navigation::default);
        for record in numbers.walk(&reader, &self.roots, !entries.rows.is_empty()) {
            let host = record.map_err(fault)?;
            let (kind, authored) = self.settled(&host.row)?;
            if let Some((outlet, (entry, _))) = host
                .outlet
                .zip(host.key.and_then(|key| tables.sides.entries.get_mut(&key)))
            {
                if entry.node == 0 {
                    entry.node = host.node;
                    entry.outlet = outlet;
                }
            }
            #[cfg(exact_native)]
            if let Some(tree) = &mut navigation {
                tree.node(&host, authored, authored.control.unwrap_or("text"))?;
            }
            let node = self.row(core, &host, kind, authored, &mut tables.sides)?;
            at.insert(host.node, tables.items.len());
            tables.items.push(Item {
                node,
                children: host.children,
            });
        }
        #[cfg(exact_native)]
        if let Some(tree) = navigation {
            tree.publish(&mut tables.sides, &entries.pushed)?;
        }
        if tables.items.len() != reader.len() as usize {
            return Err("publish every core node in a rooted scene tree".into());
        }
        Ok(Projection { tables, at })
    }

    /// Whether a revision can be built from the pending delta alone: no route, entry or
    /// native navigation fact depends on rows the delta leaves out.
    pub(super) fn delta_only(&self, entries: &routing::Entries) -> bool {
        #[cfg(exact_native)]
        if self.navigation {
            return false;
        }
        entries.rows.is_empty()
    }

    /// The last projection with only the rows the pending delta updates in place rebuilt.
    pub(super) fn update(
        &self,
        core: &exact_core::CoreSession,
        numbers: &mut NodeNumbers,
        last: &Projection,
        updates: Vec<exact_core::scene_delta::TextNode>,
    ) -> Result<Projection, String> {
        let mut next = Projection {
            tables: last.tables.clone(),
            at: last.at.clone(),
        };
        for row in updates {
            let node = numbers.number(row.id).map_err(fault)?;
            let at = *next.at.get(&node).ok_or("update a published node")?;
            let children = std::mem::take(&mut next.tables.items[at].children);
            remove_rows(&mut next.tables.sides, node);
            let (kind, authored) = self.settled(&row)?;
            let generation = row.id.generation + 1;
            let (outlet, key) = (None, None);
            let host = HostRow {
                node,
                generation,
                children,
                row,
                outlet,
                key,
            };
            let item = self.row(core, &host, kind, authored, &mut next.tables.sides)?;
            next.tables.items[at] = Item {
                node: item,
                children: host.children,
            };
        }
        Ok(next)
    }

    fn settled(&self, row: &TextNode) -> Result<(Kind, Site<'p>), String> {
        let (kind, authored) = self
            .site(row.id)
            .ok_or("publish a scene kind for every core node")?;
        Ok((settled_kind(kind, authored, row).map_err(fault)?, authored))
    }

    /// One node's item and side rows.
    fn row(
        &self,
        core: &exact_core::CoreSession,
        host: &HostRow,
        kind: Kind,
        authored: Site<'p>,
        sides: &mut exact_scene::Sides,
    ) -> Result<Node, String> {
        let points = |units: i32| units as f32 / 64.;
        let (row, node) = (&host.row, host.node);
        #[cfg(exact_native)]
        crate::native::field(sides, node, kind, authored.control.unwrap_or("text"))?;
        let [x, y, width, height] = row.frame();
        let flags = kind.flags();
        if flags & exact_scene::flag::SCROLLS != 0 && !host.children.is_empty() {
            let p = core
                .scroll_port(row.id)
                .ok_or("missing scrollport layout")?;
            side(
                sides,
                ClipRect::new(node, p.border, p.border, p.width, p.height),
            );
        }
        let item = Node::new(
            node,
            host.generation,
            kind as u32,
            flags,
            x,
            y,
            width,
            height,
        );
        let fields = row
            .display_fields(kind == Kind::Text, kind == Kind::Field)
            .map_err(fault)?;
        if let Some(role) = fields.role.filter(|r| *r != kind.role() as u32) {
            side(sides, exact_scene::Authored::new(node, role, 0, 0));
        }
        if let Some(label) = fields.label {
            insert(sides, exact_scene::Label::new(node), label);
        }
        if let Some((level, size)) = fields.heading {
            side(sides, exact_scene::Heading::new(node, level, size, 400));
        }
        if let Some(text) = fields.text {
            insert(sides, Text::new(node), text);
        }
        if let Some(layout) = row
            .layout
            .filter(|_| matches!(kind, Kind::Text | Kind::Field))
        {
            if authored.font && fields.heading.is_none() {
                side(sides, Font::new(node, points(layout.font_size)));
            }
            if authored.colour {
                side(sides, TextColour::new(node, layout.color, layout.color));
            }
            if authored.direction || cfg!(exact_typography) {
                let mut style = TextStyle {
                    node,
                    ..Default::default()
                };
                if authored.direction {
                    style.alignment = match layout.direction {
                        Direction::Ltr => TextAlign::Left,
                        Direction::Rtl => TextAlign::Right,
                    } as u32
                        + 1;
                }
                #[cfg(exact_typography)]
                {
                    if authored.direction {
                        style.direction = layout.direction as u32 + 1;
                    }
                    if authored.node_type == NodeType::TextInput as u8 {
                        style.whitespace = exact_kernel::WhiteSpace::PreWrap as u32;
                    }
                    style.baseline = points(layout.baseline);
                }
                side(sides, style);
            }
        }
        Ok(item)
    }
}

/// The last projection: its tables and each host node's place among their items.
#[derive(Clone)]
pub(super) struct Projection {
    pub tables: Tables,
    at: BTreeMap<u32, usize>,
}

fn fault(e: exact_core::CoreFault) -> String {
    format!("published scene: {e:?}")
}

/// Remove every side row keyed by `node`, in each table the selected catalogue declares.
fn remove_rows(sides: &mut exact_scene::Sides, node: u32) {
    let node = u64::from(node);
    include!(concat!(env!("OUT_DIR"), "/sides_remove.rs"));
}

/// A control's kind follows its settled type, role and value, as a cold walk derives it.
fn settled_kind(
    kind: Kind,
    site: Site<'_>,
    row: &exact_core::scene_delta::TextNode,
) -> Result<Kind, exact_core::CoreFault> {
    use exact_core::scene_delta::StringProperty::{RoleTokens, Value};
    if site.node_type != NodeType::Control as u8 {
        return Ok(kind);
    }
    let mut props = PropList::new();
    if let Some(control) = site.control {
        props.set(PropId::Type, control.into());
    }
    for (id, property) in [
        (PropId::AccessibilityRole, RoleTokens),
        (PropId::Value, Value),
    ] {
        if let Some(text) = row.properties.owned(property)? {
            props.set(id, text.into());
        }
    }
    let control = ControlKind::of(NodeType::Control, &props);
    Ok(exact_scene::kind_of(NodeType::Control, control).unwrap_or(kind))
}

impl CoreEngine<'_> {
    pub(super) fn settle(&mut self, shown: Acknowledgement, present: bool) -> Verdict {
        if shown.session != self.scene.session() {
            return Verdict::WrongSession;
        }
        if shown.generation != self.generation {
            return Verdict::StaleGeneration;
        }
        let Some(session) = &mut self.session else {
            return Verdict::OutOfOrder;
        };
        let result = session.settle_receipt(&mut self.publication, shown.revision, present);
        if result.is_err() {
            return Verdict::OutOfOrder;
        }
        if !present {
            self.scene.refused();
        } else if self.scene.acknowledge(&shown).is_err() {
            return Verdict::OutOfOrder;
        }
        Verdict::Accepted
    }
}
