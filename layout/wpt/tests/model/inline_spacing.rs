use super::{
    atomic, css_whitespace, inline, Build, Child, Display, FloatSide, LengthValue, Position,
    Writing,
};

impl Build<'_, '_, '_> {
    fn plain_block(&self, id: usize) -> bool {
        let s = &self.styles[id];
        s.unstyled && s.display == Display::Block && s.writing == Writing::default()
    }

    // A leading paragraph can move the floats together. With a fixed inline
    // size each grid still lays out its tracks in the same local space.
    pub(super) fn precedes_local_grids(&self, index: usize) -> bool {
        let elements = &self.doc.elements;
        let Some(body) = elements[index].parent else {
            return false;
        };
        let grid = |id: usize| {
            let style = &self.computed[id].style;
            elements[id].parent == Some(body)
                && self.styles[id].display == Display::Grid
                && style.float != FloatSide::None
                && style.position == Position::Relative
                && style.writing == Writing::default()
                && matches!(style.size[0], LengthValue::Px(_))
        };
        elements[index].name == "p"
            && elements[body].name == "body"
            && [0, body, index].into_iter().all(|i| self.plain_block(i))
            && elements[index]
                .children
                .iter()
                .all(|c| matches!(c, Child::Text(_)))
            && self.before_boxes.iter().all(Option::is_none)
            && self.styles.iter().all(|s| !s.positioned)
            && elements[body].children.iter().all(|child| match *child {
                Child::Text(ref text) => css_whitespace(text),
                Child::Element(i) if i == index || self.styles[i].hidden => true,
                Child::Element(i) if i < index => {
                    self.plain_block(i) && elements[i].children.is_empty()
                }
                Child::Element(i) => grid(i),
            })
            && crate::compare::only_local_geometry(
                self.doc,
                |i| grid(i) || elements[i].parent.is_some_and(grid),
                grid,
            )
    }

    pub(super) fn body_atomic_gaps(&self, body: usize, children: &[Child]) -> bool {
        let only_inline_containers = children.iter().all(|child| match child {
            Child::Text(t) => css_whitespace(t),
            Child::Element(id) => {
                let s = &self.styles[*id];
                s.hidden
                    || s.positioned
                    || s.float != FloatSide::None
                    || self.doc.elements[*id].name == "br"
                    || (inline(s.display)
                        && s.display != Display::Inline
                        && (!self.subtree_has_text(*id)
                            || (s.font.ready(self.doc) && atomic(s.display))))
            }
        });
        only_inline_containers || self.independent_inline_spacing(body, children)
    }

    // Replaced inlines and inline containers take their available width from
    // the containing block. A space may move them to another line, so the
    // checker must observe only geometry local to each box.
    fn independent_inline_spacing(&self, body: usize, children: &[Child]) -> bool {
        self.plain_block(0)
            && self.plain_block(body)
            && self.before_boxes.iter().all(Option::is_none)
            && self
                .styles
                .iter()
                .all(|s| !s.positioned && s.float == FloatSide::None)
            && children.iter().all(|child| match child {
                Child::Text(t) => css_whitespace(t),
                Child::Element(id) => match self.styles[*id].display {
                    Display::InlineGrid | Display::InlineFlex | Display::InlineBlock => true,
                    Display::Inline => self.leaves[*id].is_some(),
                    Display::Block => {
                        self.plain_block(*id) && self.doc.elements[*id].children.is_empty()
                    }
                    _ => false,
                },
            })
            && crate::compare::only_local_geometry(
                self.doc,
                |id| id > body,
                |id| {
                    self.doc.elements[id].parent == Some(body)
                        && self.computed[id].style.position == Position::Relative
                },
            )
    }
}
