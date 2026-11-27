//! Static publications in the same mount order as the session.
use crate::{catalog, mount_order};
use exact_plan::{BindingKind, EventKind, Opcode, Plan, StrId};
use std::collections::BTreeMap;
#[derive(Copy, Clone, Default)]
pub struct Site<'p> {
    pub node_type: u8,
    pub control: Option<&'p str>,
    pub root: bool,
    pub press: bool,
    pub font: bool,
    pub colour: bool,
    pub direction: bool,
}
pub fn sites(p: &Plan) -> impl Iterator<Item = Site<'_>> {
    let mut inherited = BTreeMap::new();
    mount_order(p).into_iter().map(move |id| {
        let node = p.node(id);
        let (font, colour, direction) = node.parent.map(|p| inherited[&p]).unwrap_or_default();
        let mut site = Site {
            node_type: node.node_type,
            root: node.parent.is_none(),
            press: node
                .handlers
                .iter()
                .any(|id| p.handler(id).event == EventKind::Press),
            font,
            colour,
            direction,
            control: None,
        };
        for id in node.bindings.iter() {
            let binding = p.binding(id);
            match binding.kind {
                BindingKind::Style => match catalog::name(catalog::STYLES, binding.id) {
                    Some("font_size") => site.font = true,
                    Some("text_color") => site.colour = true,
                    Some("direction") => site.direction = true,
                    _ => {}
                },
                BindingKind::Prop if catalog::name(catalog::PROPS, binding.id) == Some("type") => {
                    site.control =
                        crate::direct(p.code(binding.expr), Opcode::Str).map(|id| p.str(StrId(id)));
                }
                _ => {}
            }
        }
        inherited.insert(id, (site.font, site.colour, site.direction));
        site
    })
}
