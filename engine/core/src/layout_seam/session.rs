use super::*;
use crate::{demand::ViewQuery, journal::Write, CoreSession, Turn};
use alloc::{boxed::Box, rc::Rc};

enum HostText {
    Platform(points::PlatformText),
    Custom(Box<dyn TextMeasurer>),
}

/// Cloneable, `'static` handle to the session's host text measurer.
#[derive(Default, Clone)]
pub struct TextSource(Option<Rc<HostText>>);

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

/// The text source and per-session layout driver owned by `CoreSession`.
#[derive(Default)]
pub(crate) struct LayoutLinks {
    pub(super) text: TextSource,
    pub(crate) driver: Option<Box<dyn LayoutDriver>>,
}

/// Inputs consumed when booting a fresh layout session.
pub struct SessionInputs {
    pub id: u64,
    pub measure: Option<MeasurePoints>,
    pub column: named::FontColumn,
    pub driver: Option<LayoutDriverFactory>,
}
impl From<u64> for SessionInputs {
    fn from(id: u64) -> Self {
        Self {
            id,
            measure: None,
            column: Default::default(),
            driver: None,
        }
    }
}
impl SessionInputs {
    pub fn with_column(id: u64, index: usize) -> Option<Self> {
        Some(Self {
            id,
            measure: None,
            column: named::FontColumn::from_index(index)?,
            driver: None,
        })
    }
    pub fn session(self) -> CoreSession {
        let mut result = CoreSession::new(self.id);
        result.layout.column = self.column;
        result.layout_links.text.0 = self
            .measure
            .map(|f| Rc::new(HostText::Platform(points::PlatformText(f))));
        result.layout_links.driver = self.driver.map(|make| make());
        result
    }
}
impl CoreSession {
    pub fn set_layout_driver(&mut self, driver: Option<Box<dyn LayoutDriver>>) {
        self.layout_links.driver = driver;
    }
    pub fn set_layout_factory(&mut self, factory: Option<LayoutDriverFactory>) {
        self.layout_links.driver = factory.map(|make| make());
    }
    pub fn with_text_measurer(session_id: u64, measurer: Box<dyn TextMeasurer>) -> Self {
        let mut s = Self::new(session_id);
        s.layout_links.text.0 = Some(Rc::new(HostText::Custom(measurer)));
        s
    }
    /// The layout driver reported scrollport bounds on flush. A scroll reads only the settled row.
    pub fn scroll_port(&self, id: SlotId) -> Option<ScrollPort> {
        let r = self.layout.rows.get(id)?;
        let s = r.scroll.unwrap_or(ScrollBounds {
            left: 0,
            top: 0,
            width: r.rect.width,
            height: r.rect.height,
            overflow_bottom: r.rect.height,
        });
        let height = points(s.height);
        Some(ScrollPort {
            left: points(s.left),
            top: points(s.top),
            width: points(s.width),
            height,
            maximum: (f64::from(s.overflow_bottom) / 64. - f64::from(s.height) / 64.).max(0.),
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
            .flush(&mut self.scratch.journal, &mut self.layout_links)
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
                let kind = if enable { on } else { off };
                let j = &mut s.scratch.journal;
                s.layout.edit(id, j)?.kind = kind;
                if let Some(driver) = s.layout_links.driver.as_mut() {
                    driver.set_kind(id, kind)?;
                }
                s.layout.needs_flush = true;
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
            let Some(Write::Create(_, text_val)) = s.scratch.writes.last() else {
                return Err(CoreFault::StaleSlot);
            };
            let row = LayoutRow {
                kind,
                text: text_val.clone(),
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
                space: space.validate()?,
                #[cfg(exact_typography)]
                content_baseline: 0,
                rect: Rect::default(),
                baseline: 0,
                scroll: None,
                participates: false,
            };
            s.layout.mount(
                id,
                row,
                text,
                &mut s.scratch.journal,
                &mut s.layout_links.driver,
            )?;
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
                s.layout
                    .restyle(id, &mut s.scratch.journal, &mut s.layout_links.driver)?;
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
                s.layout
                    .restyle(id, &mut s.scratch.journal, &mut s.layout_links.driver)?;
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
            s.layout
                .restyle(id, &mut s.scratch.journal, &mut s.layout_links.driver)
        })
    }
    pub fn constrain_root(&mut self, id: SlotId, space: Constraints) -> Result<(), CoreFault> {
        self.stage(|s| {
            let space = space.validate()?;
            let row = s.layout.row(id)?;
            if row.parent.is_some() {
                return Err(CoreFault::TypeMismatch);
            }
            if row.space != space {
                s.layout.edit(id, &mut s.scratch.journal)?.space = space;
                if let Some(driver) = s.layout_links.driver.as_mut() {
                    driver.constrain_root(id, space)?;
                }
                s.layout.needs_flush = true;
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
