use super::*;
use crate::{demand::ViewQuery, journal::Write, CoreSession, Turn};
use alloc::{boxed::Box, rc::Rc};

enum HostText {
    Platform(points::PlatformText),
    Custom(Box<dyn TextMeasurer>),
}

#[derive(Default, Clone)]
pub(super) struct TextSource(Option<Rc<HostText>>);

impl core::ops::Deref for TextSource {
    type Target = dyn TextMeasurer;

    fn deref(&self) -> &Self::Target {
        match self.0.as_deref() {
            Some(HostText::Platform(host)) => host,
            Some(HostText::Custom(host)) => host.as_ref(),
            None => &MONOSPACE,
        }
    }
}

/// The text source, the optional container link and the placement a plan links: one
/// pointer to the product's static placement, so that only a product whose plan names
/// a rule links its code.
pub(crate) struct LayoutLinks {
    pub(super) text: TextSource,
    pub(super) solver: Option<ContainerSolver>,
    pub(super) placement: &'static Placement,
}
impl Default for LayoutLinks {
    fn default() -> Self {
        Self {
            text: TextSource::default(),
            solver: None,
            placement: &Placement::NONE,
        }
    }
}

/// Inputs consumed when booting a fresh layout session.
pub struct SessionInputs {
    pub id: u64,
    pub measure: Option<MeasurePoints>,
    pub column: named::FontColumn,
}
impl From<u64> for SessionInputs {
    fn from(id: u64) -> Self {
        Self {
            id,
            measure: None,
            column: Default::default(),
        }
    }
}
impl SessionInputs {
    pub fn with_column(id: u64, index: usize) -> Option<Self> {
        Some(Self {
            id,
            measure: None,
            column: named::FontColumn::from_index(index)?,
        })
    }
    pub fn session(self) -> CoreSession {
        let mut result = CoreSession::new(self.id);
        result.layout.column = self.column;
        result.layout_links.text.0 = self
            .measure
            .map(|f| Rc::new(HostText::Platform(points::PlatformText(f))));
        result
    }
}
impl CoreSession {
    pub fn set_container_solver(&mut self, solver: Option<ContainerSolver>) {
        self.layout_links.solver = solver;
    }
    pub fn set_placement(&mut self, placement: &'static Placement) {
        self.layout_links.placement = placement;
    }
    pub fn with_text_measurer(session_id: u64, measurer: Box<dyn TextMeasurer>) -> Self {
        let mut s = Self::new(session_id);
        s.layout_links.text.0 = Some(Rc::new(HostText::Custom(measurer)));
        s
    }
    /// The layout pass measured the children. A scroll reads only the settled container.
    pub fn scroll_port(&self, id: SlotId) -> Option<ScrollPort> {
        let r = self.layout.rows.get(id)?;
        let width = r.available.space.width;
        let border = dimension(r.style.border, width).ok()?;
        let top = dimension(r.style.padding[0], width).ok()?;
        let bottom = dimension(r.style.padding[2], width).ok()?;
        let paint = r.style.painted_border();
        let used = paint.map(|n| points(border) + n);
        let inner = |size: i32, i: usize, j: usize| (points(size) - used[i] - used[j]).max(0f32);
        // The current engine's range is its binary32 content height and both paddings,
        // less the port, as the measured children reported it.
        let content = r.natural.map_or(points(r.measured.height), f32::from_bits);
        let extent = points(top) + content + points(bottom);
        let height = inner(r.rect.height, 0usize, 2usize);
        Some(ScrollPort {
            left: used[3],
            top: used[0],
            width: inner(r.rect.width, 1usize, 3usize),
            height,
            maximum: (f64::from(extent) - f64::from(height)).max(0.),
        })
    }
    pub fn layout_counters(&self) -> LayoutCounters {
        self.layout.counters()
    }
    pub fn computed_style(&self, id: SlotId) -> Option<&ComputedStyle> {
        self.layout.style(id)
    }
    pub(crate) fn flush_layout(&mut self) -> Result<(), CoreFault> {
        self.layout
            .flush(&mut self.scratch.journal, &self.layout_links)
    }
}
impl Turn<'_> {
    /// A missing text binding contributes no run. An authored empty run still has metrics.
    pub fn text_present(&mut self, id: SlotId, present: bool) -> Result<(), CoreFault> {
        self.change_kind(id, LayoutKind::AbsentText, LayoutKind::Text, present)
    }
    pub(crate) fn field_multiline(&mut self, id: SlotId, multiline: bool) -> Result<(), CoreFault> {
        self.change_kind(id, LayoutKind::Field, LayoutKind::TextArea, multiline)
    }
    fn change_kind(
        &mut self,
        id: SlotId,
        off: LayoutKind,
        on: LayoutKind,
        enable: bool,
    ) -> Result<(), CoreFault> {
        self.stage(|s| {
            let Some(row) = s.layout.rows.get(id) else {
                return Ok(());
            };
            if (row.kind == off || row.kind == on) && (row.kind == on) != enable {
                let j = &mut s.scratch.journal;
                s.layout.edit(id, j)?.kind = if enable { on } else { off };
                s.layout.invalidate(id, j)?;
            }
            Ok(())
        })
    }

    pub fn layout_node(
        &mut self,
        text: &str,
        parent: Option<SlotId>,
        kind: LayoutKind,
        space: Constraints,
        site: StyleSite,
    ) -> Result<SlotId, CoreFault> {
        let id = self.create_text(text)?;
        self.stage(|s| {
            // A button box is laid out only by the placement link a plan with one links.
            if kind == LayoutKind::ButtonBox && s.layout_links.placement.button_boxes.is_none() {
                return Err(CoreFault::InvalidPlan);
            }
            let Some(Write::Create(_, text)) = s.scratch.writes.last() else {
                return Err(CoreFault::StaleSlot);
            };
            let row = LayoutRow {
                kind,
                text: text.clone(),
                site,
                state: SelectorState::default(),
                style: ComputedStyle::default(),
                inline: InlineStyle::default(),
                parent,
                subscribers: [None; 7],
                inherit_next: [None; 7],
                inherit_prev: [None; 7],
                first: None,
                last: None,
                prev: None,
                next: None,
                available: Available::root(space.validate()?),
                measured: Measurement::default(),
                precise: None,
                natural: None,
                #[cfg(exact_typography)]
                content_baseline: 0,
                rect: Rect::default(),
                baseline: 0,
                dirty: false,
                participates: false,
                caption: false,
                job: false,
            };
            s.layout.mount(id, row, &mut s.scratch.journal)?;
            if let Some(p) = parent {
                s.append_child(p, id)?;
            }
            Ok(id)
        })
    }
    pub fn selector_state(&mut self, id: SlotId, change: StateChange) -> Result<(), CoreFault> {
        self.stage(|s| {
            let row = s.layout.edit(id, &mut s.scratch.journal)?;
            if row.site.event(&mut row.state, change)? {
                s.layout.restyle(id, &mut s.scratch.journal)?;
            }
            Ok(())
        })
    }
    pub fn set_style_value(
        &mut self,
        id: SlotId,
        property: StylePropId,
        value: Option<StyleOperand>,
    ) -> Result<(), CoreFault> {
        self.stage(|s| {
            if s.layout
                .edit(id, &mut s.scratch.journal)?
                .inline
                .set(property, value)?
            {
                s.layout.restyle(id, &mut s.scratch.journal)?;
            }
            Ok(())
        })
    }
    pub fn set_layout_style(&mut self, id: SlotId, site: StyleSite) -> Result<(), CoreFault> {
        self.stage(|s| {
            let r = s.layout.edit(id, &mut s.scratch.journal)?;
            r.site = site;
            let last = r.parent.is_some() && r.next.is_none();
            r.site.last(&mut r.state, last)?;
            s.layout.restyle(id, &mut s.scratch.journal)
        })
    }
    pub fn constrain_root(&mut self, id: SlotId, space: Constraints) -> Result<(), CoreFault> {
        self.stage(|s| {
            let space = space.validate()?;
            let row = s.layout.row(id)?;
            if row.parent.is_some() {
                return Err(CoreFault::TypeMismatch);
            }
            if row.available.space != space {
                s.layout.edit(id, &mut s.scratch.journal)?.available = Available::root(space);
                s.layout.invalidate(id, &mut s.scratch.journal)?;
            }
            Ok(())
        })
    }
}
impl ViewQuery<'_, '_> {
    pub fn layout(&mut self, id: SlotId) -> Result<LayoutOutput, CoreFault> {
        self.turn.guarded(|s| {
            s.flush_layout()?;
            s.layout.output(id).ok_or(CoreFault::StaleSlot)
        })
    }
    pub fn computed_style(&mut self, id: SlotId) -> Result<ComputedStyle, CoreFault> {
        self.turn
            .guarded(|s| s.layout.style(id).ok_or(CoreFault::StaleSlot)?.try_copy())
    }
}
