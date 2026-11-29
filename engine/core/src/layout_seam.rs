//! Candidate layout in slot pages. Geometry is relative to the parent content
//! node's border-box origin. Each root has independent available space.
mod absolute;
mod button_box;
pub mod eligibility;
mod points;
use points::{points, PointFlow};
pub use points::{MeasurePoints, PointFrame, TextRequest};
mod container;
mod session;
use crate::{
    journal::TxnJournal, scene_delta::Text, slot::PagedColumn, style_ir::*, CoreFault, SlotId,
};
use alloc::vec::Vec;
pub use container::{
    Container, ContainerContext, ContainerItem, ContainerReceipt, ContainerResult, ContainerSolver,
    LeafSource, PlacedItem,
};
pub(crate) use session::LayoutLinks;

type AbsolutePass = fn(
    &mut LayoutSeam,
    SlotId,
    [i32; 2],
    &mut TxnJournal,
    &LayoutLinks,
    u16,
) -> Result<(), CoreFault>;
type CentrePass = fn(
    &mut LayoutSeam,
    SlotId,
    Option<i32>,
    Measurement,
    Option<[f32; 3]>,
    &mut TxnJournal,
) -> Result<(Measurement, Option<[f32; 3]>), CoreFault>;
/// The out-of-flow placement of absolutely positioned boxes, linked by a plan that has one.
#[derive(Clone, Copy)]
pub struct Absolute(AbsolutePass, eligibility::PlacementCheck);
/// A block button box's safe centring, linked by a plan that has a button box.
#[derive(Clone, Copy)]
pub struct ButtonBoxes(CentrePass, eligibility::PlacementCheck);
pub const ABSOLUTE: Absolute = Absolute(absolute::place, absolute::admit);
pub const BUTTON_BOXES: ButtonBoxes = ButtonBoxes(button_box::centre, button_box::admit);
/// Layout a product links by use; a plan with neither kind of node links neither.
#[derive(Clone, Copy, Default)]
pub struct Placement {
    pub absolute: Option<Absolute>,
    pub button_boxes: Option<ButtonBoxes>,
}
impl Placement {
    /// No placement: what a session lays out before its plan links any.
    pub const NONE: Self = Self {
        absolute: None,
        button_boxes: None,
    };
    /// The admission checks the linked placement adds; a plan whose nodes need an unlinked
    /// one is refused as unlinked instead.
    pub fn checks(&self) -> alloc::vec::Vec<eligibility::PlacementCheck> {
        [self.absolute.map(|a| a.1), self.button_boxes.map(|b| b.1)]
            .into_iter()
            .flatten()
            .collect()
    }
}
pub use session::SessionInputs;
/// Number of layout levels, including the root, supported by the solver.
pub const MAX_LAYOUT_DEPTH: u16 = 128;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Constraints {
    pub width: i32,
    pub height: i32,
}
impl Constraints {
    pub const fn new(width: i32, height: i32) -> Self {
        Self { width, height }
    }
    /// Convert a positive host viewport to the solver's nearest 1/64 point.
    pub fn from_points(width: f32, height: f32) -> Option<Self> {
        fn length(points: f32) -> Option<i32> {
            let rounded = f64::from(points) * 64. + 0.5;
            (1. ..f64::from(i32::MAX) + 1.)
                .contains(&rounded)
                .then_some(rounded as i32)
        }
        Some(Self::new(length(width)?, length(height)?))
    }
    fn validate(self) -> Result<Self, CoreFault> {
        if self.width < 0 || self.height < 0 {
            return Err(CoreFault::OutOfBounds);
        }
        Ok(self)
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Measurement {
    pub width: i32,
    pub height: i32,
    pub baseline: i32,
}
pub(crate) fn point_units(v: f32) -> Result<i32, CoreFault> {
    let scaled = f64::from(v) * 64. + 0.5;
    (v >= 0. && scaled < f64::from(i32::MAX) + 1.)
        .then_some(scaled as i32)
        .ok_or(CoreFault::OutOfBounds)
}
/// The fixed layout input, and the resolved text style a point-space host measures with:
/// its exact size, effective weight and line height.
#[derive(Clone, Copy)]
pub struct FontSize {
    pub units: i32,
    pub points: f32,
    pub weight: u16,
    pub direction: Direction,
    pub alignment: u8,
    pub field: bool,
    /// A named style's leading times the size; `None` is normal.
    pub leading: Option<f32>,
}
/// The host boundary of text measurement. Every method is the host's to answer; a hostless
/// grid measurer answers through [`Grid`].
pub trait TextMeasurer {
    /// A text node's measurement, with its exact point receipt when the host has one.
    fn receipt(
        &self,
        text: &str,
        size: FontSize,
        width: i32,
    ) -> Result<(Measurement, Option<[f32; 3]>), CoreFault>;
    /// A field's measurement from its one- or two-line sample.
    fn field_receipt(
        &self,
        multiline: bool,
        size: FontSize,
        width: i32,
    ) -> Result<(Measurement, Option<[f32; 3]>), CoreFault>;
    /// A measurement without wrapping.
    fn unwrapped(
        &self,
        text: &str,
        size: FontSize,
        available: i32,
    ) -> Result<(Measurement, Option<[f32; 3]>), CoreFault>;
    fn min_content(&self, text: &str, size: FontSize) -> Result<Measurement, CoreFault>;
    /// The host answers in points, and positions follow its receipts.
    fn point_geometry(&self) -> bool;
}
/// A hostless measurer on the 1/64 grid: one question, no point receipts.
pub trait GridMeasure {
    fn measure(&self, text: &str, font_size: i32, width: i32) -> Result<Measurement, CoreFault>;
}
/// Field samples a measurer answers for a one- and two-line field.
pub const FIELD_SAMPLES: [&str; 2] = [
    "00000000000000000000",
    "00000000000000000000\n00000000000000000000",
];
/// A grid measurer at the host boundary.
pub struct Grid<M>(pub M);
impl<M: GridMeasure> TextMeasurer for Grid<M> {
    fn receipt(
        &self,
        text: &str,
        size: FontSize,
        width: i32,
    ) -> Result<(Measurement, Option<[f32; 3]>), CoreFault> {
        Ok((self.0.measure(text, size.units, width)?, None))
    }
    fn field_receipt(
        &self,
        multiline: bool,
        size: FontSize,
        width: i32,
    ) -> Result<(Measurement, Option<[f32; 3]>), CoreFault> {
        let sample = FIELD_SAMPLES[usize::from(multiline)];
        Ok((self.0.measure(sample, size.units, width)?, None))
    }
    fn unwrapped(
        &self,
        text: &str,
        size: FontSize,
        available: i32,
    ) -> Result<(Measurement, Option<[f32; 3]>), CoreFault> {
        Ok((self.0.measure(text, size.units, available)?, None))
    }
    fn min_content(&self, text: &str, size: FontSize) -> Result<Measurement, CoreFault> {
        self.0.measure(text, size.units, 0)
    }
    fn point_geometry(&self) -> bool {
        false
    }
}
/// The grid measurer hostless fixtures link as their text measurer.
pub const MONOSPACE: Grid<Monospace> = Grid(Monospace);
pub struct Monospace;
impl GridMeasure for Monospace {
    fn measure(&self, text: &str, font_size: i32, width: i32) -> Result<Measurement, CoreFault> {
        let advance = (font_size / 2).max(1);
        let wrap = (width / advance).max(1) as usize;
        let mut widest = 0;
        let mut lines = 0usize;
        for line in text.split('\n') {
            let n = line.chars().count();
            widest = widest.max(n.min(wrap));
            lines = lines
                .checked_add(n.max(1).div_ceil(wrap))
                .ok_or(CoreFault::IntegerOverflow)?;
        }
        Ok(Measurement {
            width: mul(usize_i32(widest)?, advance)?.min(width),
            height: mul(usize_i32(lines)?, font_size)?,
            baseline: font_size - font_size / 4,
        })
    }
}
fn usize_i32(n: usize) -> Result<i32, CoreFault> {
    i32::try_from(n).map_err(|_| CoreFault::IntegerOverflow)
}
fn add(a: i32, b: i32) -> Result<i32, CoreFault> {
    a.checked_add(b).ok_or(CoreFault::IntegerOverflow)
}
fn mul(a: i32, b: i32) -> Result<i32, CoreFault> {
    a.checked_mul(b).ok_or(CoreFault::IntegerOverflow)
}
fn inset(n: i32, pad: i32) -> i32 {
    n.saturating_sub(pad).max(0)
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum LayoutKind {
    Container,
    Text,
    Field,
    Button,
    AbsentText,
    TextArea,
    Scroll,
    /// A pressable without a destination: the current engine's button box. In block flow
    /// an automatic width is its fit-content width, and a block button's content is
    /// centred safely in the block axis.
    ButtonBox,
}
impl LayoutKind {
    pub fn is_text(self) -> bool {
        matches!(
            self,
            Self::Text | Self::Field | Self::AbsentText | Self::TextArea
        )
    }
    pub(crate) fn wire(n: u32) -> Option<Self> {
        [
            Self::Container,
            Self::Text,
            Self::Field,
            Self::Button,
            Self::AbsentText,
            Self::TextArea,
            Self::Scroll,
            Self::ButtonBox,
        ]
        .get(n as usize)
        .copied()
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LayoutCounters {
    pub solver_work: u64,
    pub nodes_measured: u64,
    pub containers_laid_out: u64,
    pub boundary_short_circuits: u64,
    pub rollback_records_replayed: u64,
    pub child_visits: u64,
    pub line_item_reads: u64,
    pub restyle_visits: u64,
    /// Host text questions: receipts, unwrapped and minimum-content measurements.
    pub host_measurements: u64,
    /// Questions a selected job asked its children's solvers.
    pub solver_questions: u64,
}
/// A committed scroll container's inner clip and furthest vertical offset in pixels.
pub struct ScrollPort {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
    pub maximum: f64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayoutOutput {
    pub precise: Option<PointFrame>,
    #[cfg(exact_typography)]
    pub(crate) content_baseline: u32,
    pub text: crate::style_ir::TextPresentation,
    pub appearance: u8,
    /// The box is positioned, relatively or absolutely.
    pub relative: bool,
    pub parent: Option<SlotId>,
    pub rect: Rect,
    pub baseline: i32,
    pub color: u32,
    pub font_size: i32,
    pub direction: Direction,
    pub display: Display,
}
impl LayoutOutput {
    pub(crate) fn wire_size(self) -> usize {
        38 + usize::from(self.precise.is_some()) * 20
            + usize::from(self.has_presentation()) * 5
            + usize::from(self.text.start != Default::default()) * 7
    }
    pub(crate) fn has_presentation(self) -> bool {
        self.text != Default::default() || self.relative || self.appearance != 0
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Available {
    assigned: [Option<i32>; 2],
    /// A job kept this text's unwrapped lines at its assigned width.
    unwrapped: bool,
    definite_height_basis: bool,
    space: Constraints,
    flex_item: bool,
    fill_width: bool,
    fill_height: bool,
}
impl Available {
    fn root(space: Constraints) -> Self {
        Self {
            space,
            assigned: [None; 2],
            unwrapped: false,
            definite_height_basis: true,
            flex_item: false,
            fill_width: true,
            fill_height: false,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LayoutRow {
    kind: LayoutKind,
    text: Text,
    site: StyleSite,
    state: SelectorState,
    style: ComputedStyle,
    inline: InlineStyle,
    parent: Option<SlotId>,
    first: Option<SlotId>,
    last: Option<SlotId>,
    prev: Option<SlotId>,
    next: Option<SlotId>,
    // Each inherited input has its own list of direct consumers.
    subscribers: [Option<SlotId>; 7],
    inherit_prev: [Option<SlotId>; 7],
    inherit_next: [Option<SlotId>; 7],
    available: Available,
    measured: Measurement,
    precise: Option<PointFrame>,
    /// The binary32 content height in points, where a child reported point geometry.
    natural: Option<u32>,
    #[cfg(exact_typography)]
    content_baseline: u32,
    rect: Rect,
    baseline: i32,
    dirty: bool,
    participates: bool,
    caption: bool,
    /// A selected job placed this container's children.
    job: bool,
}
impl LayoutRow {
    pub(crate) fn try_copy(&self) -> Result<Self, CoreFault> {
        Ok(Self {
            text: self.text.clone(),
            site: self.site.clone(),
            state: self.state.try_copy()?,
            style: self.style.try_copy()?,
            inline: self.inline.try_copy()?,
            ..*self
        })
    }
    fn output(&self) -> LayoutOutput {
        LayoutOutput {
            precise: self.precise,
            #[cfg(exact_typography)]
            content_baseline: self.content_baseline,
            text: self.style.text,
            appearance: self.style.appearance
                | (u8::from(
                    self.style.appearance != 0 && self.style.written(StylePropId::APPEARANCE),
                ) << 3),
            // Relative and absolute boxes are both positioned: they paint in the
            // positioned layer.
            relative: self.style.relative || self.style.absolute,
            parent: self.parent,
            rect: self.rect,
            baseline: self.baseline,
            color: self.style.color,
            font_size: self.style.font_size,
            direction: self.style.direction,
            display: self.style.display,
        }
    }
    fn overflow(&self) -> [u16; 2] {
        let mut axes = self.style.overflow;
        if self.kind == LayoutKind::Scroll && !self.style.written(StylePropId::OVERFLOW_Y) {
            axes[1] = 3;
        }
        axes
    }
    fn font(&self) -> FontSize {
        let style = &self.style;
        let points = style.text.size(style.font_size);
        let start = style.text.start;
        FontSize {
            units: style.font_size,
            points,
            direction: style.direction,
            alignment: style.text.alignment,
            field: matches!(self.kind, LayoutKind::Field | LayoutKind::TextArea),
            weight: match (style.text.weight, start.weight) {
                (0, 0) => 400,
                (0, start) => start,
                (own, _) => own,
            },
            leading: (start.leading != 0).then(|| f32::from_bits(start.leading) * points),
        }
    }
    fn outer(&self) -> Measurement {
        Measurement {
            width: self.rect.width,
            height: self.rect.height,
            baseline: self.baseline,
        }
    }
}
#[derive(Default)]
pub struct LayoutSeam {
    column: named::FontColumn,
    pub(crate) rows: PagedColumn<LayoutRow>,
    dirty: Vec<SlotId>,
    #[cfg(debug_assertions)]
    counters: LayoutCounters,
    /// Host questions a selected job's measured leaves asked.
    #[cfg(debug_assertions)]
    asked: alloc::rc::Rc<core::cell::Cell<u64>>,
}
impl LayoutSeam {
    pub(crate) fn begin(&mut self) {
        #[cfg(debug_assertions)]
        {
            self.counters = LayoutCounters::default();
        }
        debug_assert!(self.dirty.is_empty());
    }
    pub(crate) fn commit(&mut self) {
        self.dirty.clear();
    }
    pub(crate) fn rollback_row(
        &mut self,
        slot: u32,
        old: Option<(u32, LayoutRow)>,
    ) -> Result<(), CoreFault> {
        *self.rows.rows.get_mut(slot).ok_or(CoreFault::OutOfBounds)? = old;
        #[cfg(debug_assertions)]
        {
            self.counters.rollback_records_replayed += 1;
        }
        Ok(())
    }
    pub(crate) fn rollback_page(&mut self, slot: u32) -> Result<(), CoreFault> {
        self.rows.rows.discard_page(slot)?;
        #[cfg(debug_assertions)]
        {
            self.counters.rollback_records_replayed += 1;
        }
        Ok(())
    }
    pub fn counters(&self) -> LayoutCounters {
        #[cfg(debug_assertions)]
        {
            self.counters
        }
        #[cfg(not(debug_assertions))]
        {
            Default::default()
        }
    }
    pub fn output(&self, id: SlotId) -> Option<LayoutOutput> {
        self.rows.get(id).map(LayoutRow::output)
    }
    pub fn style(&self, id: SlotId) -> Option<&ComputedStyle> {
        self.rows.get(id).map(|r| &r.style)
    }
    pub(crate) fn require_container(&self, id: SlotId) -> Result<(), CoreFault> {
        if self.row(id)?.kind.is_text() {
            return Err(CoreFault::TypeMismatch);
        }
        Ok(())
    }
    fn row(&self, id: SlotId) -> Result<&LayoutRow, CoreFault> {
        self.rows.get(id).ok_or(CoreFault::StaleSlot)
    }
    fn log(&mut self, id: SlotId, j: &mut TxnJournal) -> Result<(), CoreFault> {
        j.before_layout(id, &mut self.rows)
    }
    fn edit(&mut self, id: SlotId, j: &mut TxnJournal) -> Result<&mut LayoutRow, CoreFault> {
        self.log(id, j)?;
        self.rows
            .rows
            .get_mut(id.slot)
            .and_then(Option::as_mut)
            .filter(|(g, _)| *g == id.generation)
            .map(|(_, r)| r)
            .ok_or(CoreFault::StaleSlot)
    }
    fn invalidate(&mut self, id: SlotId, j: &mut TxnJournal) -> Result<(), CoreFault> {
        if !self.row(id)?.dirty {
            self.dirty.try_reserve(1)?;
            self.edit(id, j)?.dirty = true;
            self.dirty.push(id);
        }
        Ok(())
    }
    fn mount(
        &mut self,
        id: SlotId,
        mut row: LayoutRow,
        j: &mut TxnJournal,
    ) -> Result<(), CoreFault> {
        if let Some(p) = row.parent {
            let parent = self.row(p)?;
            if parent.kind.is_text() {
                return Err(CoreFault::TypeMismatch);
            }
            row.prev = parent.last;
            if let Some(prev) = row.prev {
                self.edit(prev, j)?.next = Some(id);
                self.last(prev, false, j)?;
            }
            let parent = self.edit(p, j)?;
            parent.first = parent.first.or(Some(id));
            parent.last = Some(id);
            self.invalidate(p, j)?;
            row.site.last(&mut row.state, true)?;
        }
        #[cfg(debug_assertions)]
        {
            self.counters.restyle_visits += 1;
        }
        row.style = row.site.compute(
            &row.state,
            &row.inline,
            row.parent.and_then(|p| self.style(p)),
            self.column,
        )?;
        self.log(id, j)?;
        let inherits = row.style.inherits;
        self.rows.insert(id, row)?;
        self.subscribe(id, 0, inherits, j)?;
        self.invalidate(id, j)
    }
    pub(crate) fn place_before(
        &mut self,
        id: SlotId,
        parent: SlotId,
        before: Option<SlotId>,
        forward: Option<bool>,
        j: &mut TxnJournal,
    ) -> Result<(), CoreFault> {
        let row = self.row(id)?;
        if row.parent != Some(parent) || before == Some(id) {
            return Err(CoreFault::StaleBase);
        }
        let (prev, next) = (row.prev, row.next);
        if next == before {
            return Ok(());
        }
        if let Some(b) = before {
            if self.row(b)?.parent != Some(parent) {
                return Err(CoreFault::StaleBase);
            }
        }
        // In a settled vertical flow a permutation preserves the total extent.
        // Reposition only the intersected rows. A changed first baseline, an
        // unsettled extent, a horizontal flow or a box out of flow goes through the
        // regular solver.
        let container = self.row(parent)?;
        let patch = if let Some(forward) = forward.filter(|_| {
            !container.dirty
                && !container.job
                && row.participates
                && !row.style.absolute
                && container.participates
                && container.style.wrap == 0
                && container.style.justify == 0
                && container.style.align_content == 0
                && !(container.style.display == Display::Flex
                    && container.style.flex_direction == FlexDirection::Row)
        }) {
            let basis = container.available.space.width;
            let edge = box_edges(&container.style, basis)?[0];
            let begin = if forward { Some(id) } else { before };
            begin
                .and_then(|h| self.rows.get(h))
                .filter(|r| r.participates && r.rect.y > edge)
                .map(|r| {
                    (
                        if forward { next } else { Some(id) },
                        if forward { before } else { next },
                        r.rect.y,
                        r.points()[1],
                        // The flow stacks a block's children flush.
                        if container.style.display == Display::Flex {
                            container.style.gap[0]
                        } else {
                            StyleValue::Length(0)
                        },
                        basis,
                    )
                })
        } else {
            None
        };
        let was_last = container.last;
        if let Some(prev) = prev {
            self.edit(prev, j)?.next = next
        } else {
            self.edit(parent, j)?.first = next
        }
        if let Some(next) = next {
            self.edit(next, j)?.prev = prev
        } else {
            self.edit(parent, j)?.last = prev
        }
        let left = if let Some(b) = before {
            self.row(b)?.prev
        } else {
            self.row(parent)?.last
        };
        if let Some(l) = left {
            self.edit(l, j)?.next = Some(id)
        } else {
            self.edit(parent, j)?.first = Some(id)
        }
        if let Some(b) = before {
            self.edit(b, j)?.prev = Some(id)
        } else {
            self.edit(parent, j)?.last = Some(id)
        }
        let r = self.edit(id, j)?;
        r.prev = left;
        r.next = before;
        let last = self.row(parent)?.last;
        if was_last != last {
            if let Some(l) = was_last {
                self.last(l, false, j)?
            }
            if let Some(l) = last {
                self.last(l, true, j)?
            }
        }
        if let Some((mut cursor, stop, mut y, mut point_y, gap, basis)) = patch {
            let gap = dimension(gap, basis)?;
            while cursor != stop {
                let h = cursor.ok_or(CoreFault::StaleBase)?;
                #[cfg(debug_assertions)]
                {
                    self.counters.child_visits += 1;
                }
                let row = self.row(h)?;
                cursor = row.next;
                if row.style.absolute {
                    // Out of flow: a box beside it keeps its insets.
                    self.invalidate(parent, j)?;
                } else if row.participates {
                    let height = row.rect.height;
                    let mut frame = row.points();
                    if row.rect.y != y || frame[1] != point_y {
                        frame[1] = point_y;
                        let row = self.edit(h, j)?;
                        row.rect.y = y;
                        row.precise = PointFrame::pack(frame, row.rect, row.baseline);
                    }
                    if cursor != stop {
                        y = add(add(y, height)?, gap)?;
                        point_y += frame[3] + points(gap);
                    }
                }
            }
            Ok(())
        } else {
            self.invalidate(parent, j)
        }
    }
    pub(crate) fn unmount(&mut self, id: SlotId, j: &mut TxnJournal) -> Result<(), CoreFault> {
        let Some(row) = self.rows.get(id) else {
            return Ok(());
        };
        let (parent, prev, next, mut child) = (row.parent, row.prev, row.next, row.first);
        self.subscribe(id, row.style.inherits, 0, j)?;
        if let Some(p) = parent {
            if let Some(prev) = prev {
                self.edit(prev, j)?.next = next;
            } else {
                self.edit(p, j)?.first = next;
            }
            if let Some(next) = next {
                self.edit(next, j)?.prev = prev;
            } else {
                self.edit(p, j)?.last = prev;
                if let Some(prev) = prev {
                    self.last(prev, true, j)?;
                }
            }
            self.invalidate(p, j)?;
        }
        while let Some(c) = child {
            let row = self.edit(c, j)?;
            row.inherit_next = [None; 7];
            row.inherit_prev = [None; 7];
            child = row.next;
            row.parent = None;
            row.prev = None;
            row.next = None;
            row.available = Available::root(row.available.space);
            row.site.last(&mut row.state, false)?;
            self.restyle(c, j)?;
            self.invalidate(c, j)?;
        }
        self.log(id, j)?;
        self.rows.remove(id);
        Ok(())
    }
    pub(crate) fn set_text(
        &mut self,
        id: SlotId,
        text: &Text,
        j: &mut TxnJournal,
    ) -> Result<(), CoreFault> {
        if self
            .rows
            .get(id)
            .is_some_and(|r| r.kind.is_text() && r.text != *text)
        {
            self.edit(id, j)?.text = text.clone();
            self.invalidate(id, j)?;
        }
        Ok(())
    }
    fn last(&mut self, id: SlotId, on: bool, j: &mut TxnJournal) -> Result<(), CoreFault> {
        let row = self.edit(id, j)?;
        if row.site.last(&mut row.state, on)? {
            self.restyle(id, j)?;
        }
        Ok(())
    }
    fn subscribe(
        &mut self,
        id: SlotId,
        old: u8,
        new: u8,
        j: &mut TxnJournal,
    ) -> Result<(), CoreFault> {
        if old == new {
            return Ok(());
        }
        let Some(parent) = self.row(id)?.parent else {
            return Ok(());
        };
        for port in 0..7 {
            let bit = 1 << port;
            if (old ^ new) & bit == 0 {
                continue;
            }
            if new & bit != 0 {
                let head = self.row(parent)?.subscribers[port];
                if let Some(next) = head {
                    self.edit(next, j)?.inherit_prev[port] = Some(id);
                }
                self.edit(parent, j)?.subscribers[port] = Some(id);
                self.edit(id, j)?.inherit_next[port] = head;
            } else {
                let row = self.row(id)?;
                let (prev, next) = (row.inherit_prev[port], row.inherit_next[port]);
                if let Some(prev) = prev {
                    self.edit(prev, j)?.inherit_next[port] = next;
                } else {
                    self.edit(parent, j)?.subscribers[port] = next;
                }
                if let Some(next) = next {
                    self.edit(next, j)?.inherit_prev[port] = prev;
                }
                let row = self.edit(id, j)?;
                row.inherit_prev[port] = None;
                row.inherit_next[port] = None;
            }
        }
        Ok(())
    }
    fn restyle(&mut self, id: SlotId, j: &mut TxnJournal) -> Result<(), CoreFault> {
        let mut todo = Vec::new();
        todo.try_reserve(1)?;
        todo.push(id);
        while let Some(id) = todo.pop() {
            #[cfg(debug_assertions)]
            {
                self.counters.restyle_visits += 1;
            }
            let row = self.row(id)?;
            let new = row.site.compute(
                &row.state,
                &row.inline,
                row.parent.and_then(|p| self.style(p)),
                self.column,
            )?;
            if new == row.style {
                continue;
            }
            let changes = new.inherited_changes(&row.style);
            for (port, head) in row.subscribers.iter().enumerate() {
                let bit = 1 << port;
                if changes & bit == 0 {
                    continue;
                }
                let mut child = *head;
                while let Some(c) = child {
                    let consumer = self.row(c)?;
                    // Union of changed input lists, visiting the cascade once per consumer.
                    if consumer.style.inherits & changes & (bit - 1) == 0 {
                        todo.try_reserve(1)?;
                        todo.push(c);
                    }
                    child = consumer.inherit_next[port];
                }
            }
            self.subscribe(id, row.style.inherits, new.inherits, j)?;
            let relayout = !new.layout_equal(&self.row(id)?.style);
            self.edit(id, j)?.style = new;
            if relayout {
                self.invalidate(id, j)?;
            }
        }
        Ok(())
    }
    pub(crate) fn flush(
        &mut self,
        j: &mut TxnJournal,
        links: &LayoutLinks,
    ) -> Result<(), CoreFault> {
        self.flush_boundaries(j, links, |before, after| before == after)
    }
    fn flush_boundaries(
        &mut self,
        j: &mut TxnJournal,
        links: &LayoutLinks,
        same: impl Fn(Measurement, Measurement) -> bool,
    ) -> Result<(), CoreFault> {
        let mut cursor = 0;
        while let Some(&id) = self.dirty.get(cursor) {
            cursor += 1;
            let Some(row) = self.rows.get(id).filter(|r| r.dirty) else {
                continue;
            };
            let (parent, before, available) = (row.parent, row.outer(), row.available);
            let previous_points = row.points();
            let was_visible = row.participates;
            let assigned = available.assigned.iter().any(Option::is_some);
            let after = self.solve(id, available, j, links, 0)?;
            if let Some(p) = parent {
                if !assigned
                    && previous_points[2..] == self.row(id)?.points()[2..]
                    && was_visible == self.row(id)?.participates
                    && same(before, after)
                {
                    #[cfg(debug_assertions)]
                    {
                        self.counters.boundary_short_circuits += 1;
                    }
                } else {
                    self.invalidate(p, j)?;
                }
            }
        }
        self.dirty.clear();
        Ok(())
    }
    fn solve(
        &mut self,
        id: SlotId,
        available: Available,
        j: &mut TxnJournal,
        links: &LayoutLinks,
        depth: u16,
    ) -> Result<Measurement, CoreFault> {
        self.solve_placed(id, available, j, links, depth, None)
    }
    fn solve_placed(
        &mut self,
        id: SlotId,
        available: Available,
        j: &mut TxnJournal,
        links: &LayoutLinks,
        depth: u16,
        child: Option<container::ChildPlacement>,
    ) -> Result<Measurement, CoreFault> {
        let row = self.row(id)?;
        if !row.dirty && row.available == available {
            return Ok(row.outer());
        }
        if depth >= MAX_LAYOUT_DEPTH {
            return Err(CoreFault::DepthBudgetExceeded);
        }
        #[cfg(debug_assertions)]
        {
            self.counters.nodes_measured += 1;
        }
        let row = self.row(id)?;
        let style = &row.style;
        // An absolutely positioned box is laid out only by the link a plan with one links.
        if style.absolute && links.placement.absolute.is_none() {
            return Err(CoreFault::InvalidPlan);
        }
        let space = available.space;
        let edge = box_edges(style, space.width)?;
        let edges = [add(edge[1], edge[3])?, add(edge[0], edge[2])?];
        let outer = |size: StyleValue, axis, basis, fill: bool| -> Result<Option<i32>, CoreFault> {
            if let Some(size) = available.assigned[axis] {
                return Ok(Some(size));
            }
            let length = if axis == 1
                && !available.definite_height_basis
                && matches!(size, StyleValue::Percent(_))
            {
                None
            } else {
                size.length(basis)?
            };
            Ok(match length {
                Some(n) if style.border_box => Some(n.max(edges[axis])),
                Some(n) => Some(add(n.max(0), edges[axis])?),
                None => fill.then_some(basis),
            })
        };
        let fill_width = available.fill_width
            && (available.flex_item
                || !matches!(
                    row.kind,
                    LayoutKind::Button
                        | LayoutKind::Field
                        | LayoutKind::TextArea
                        | LayoutKind::ButtonBox
                ));
        let width = outer(style.width, 0usize, space.width, fill_width)?;
        let height = outer(style.height, 1usize, space.height, available.fill_height)?;
        let content = Constraints::new(
            inset(width.unwrap_or(space.width), edges[0]),
            inset(height.unwrap_or(space.height), edges[1]),
        );
        let caption = row
            .parent
            .and_then(|p| self.rows.get(p))
            .is_some_and(|p| p.kind == LayoutKind::Button || p.caption);
        let hidden = style.display == Display::None || caption;
        let (measured, precise) = if hidden {
            (Measurement::default(), None)
        } else if row.kind == LayoutKind::Button {
            let [width, height] = named::BUTTON_SIZE;
            (
                Measurement {
                    width,
                    height,
                    baseline: height,
                },
                None,
            )
        } else if row.kind == LayoutKind::AbsentText && links.text.point_geometry() {
            (Measurement::default(), None)
        } else if row.kind.is_text() {
            #[cfg(debug_assertions)]
            {
                self.counters.host_measurements += 1;
            }
            let row = self.row(id)?;
            let text = row.text.try_string()?;
            let size = row.font();
            let (result, precise) = match row.kind {
                LayoutKind::Field => links.text.field_receipt(false, size, content.width)?,
                LayoutKind::TextArea => links.text.field_receipt(true, size, content.width)?,
                _ if available.unwrapped => links.text.unwrapped(&text, size, space.width)?,
                _ => links.text.receipt(&text, size, content.width)?,
            };
            if result.width < 0
                || result.height < 0
                || !(0..=result.height).contains(&result.baseline)
            {
                return Err(CoreFault::OutOfBounds);
            }
            (result, precise)
        } else {
            let flow = Flow {
                overflow: row.overflow(),
                row: style.display == Display::Flex && style.flex_direction == FlexDirection::Row,
                align: if style.display == Display::Block {
                    Align::Stretch
                } else {
                    style.align
                },
                rtl: style.direction == Direction::Rtl,
                gap: if style.display == Display::Flex {
                    dimension(
                        style.gap[usize::from(style.flex_direction == FlexDirection::Row)],
                        space.width,
                    )?
                } else {
                    0
                },
                edge,
                content,
                definite_width: width.is_some(),
                definite_height: height.is_some(),
                flex: style.display == Display::Flex,
                wrap: style.wrap,
                cross_gap: dimension(
                    style.gap[usize::from(style.flex_direction != FlexDirection::Row)],
                    space.width,
                )?,
                justify: style.justify,
                align_content: style.align_content,
            };
            if let Some(placement) = child {
                if row.first != Some(placement.node) || row.last != Some(placement.node) {
                    return Err(CoreFault::StaleSlot);
                }
                (placement.install)(
                    self,
                    placement.node,
                    placement.rect,
                    placement.unwrapped,
                    &flow,
                    j,
                    links,
                    depth + 1,
                )?
            } else {
                self.flow(row.first, flow, j, links, depth + 1)?
            }
        };
        let kind = self.row(id)?.kind;
        if let Some(Absolute(place, _)) = links.placement.absolute {
            if !hidden && !kind.is_text() && kind != LayoutKind::Button {
                if let (Some(w), Some(h)) = (width, height) {
                    place(self, id, [w, h], j, links, depth)?;
                }
            }
        }
        let row = self.row(id)?;
        let centre = links.placement.button_boxes;
        let (measured, precise) = match centre {
            Some(ButtonBoxes(centre, _))
                if row.kind == LayoutKind::ButtonBox
                    && row.style.display == Display::Block
                    && !hidden =>
            {
                let inner = height.map(|_| content.height);
                centre(self, id, inner, measured, precise, j)?
            }
            _ => (measured, precise),
        };
        let row = self.edit(id, j)?;
        let [x, y, ..] = row.points();
        row.measured = measured;
        row.rect.width = if hidden {
            0
        } else {
            match width {
                Some(width) => width,
                None => add(measured.width, edges[0])?,
            }
        };
        row.rect.height = if hidden {
            0
        } else {
            match height {
                Some(height) => height,
                None => add(measured.height, edges[1])?,
            }
        };
        row.baseline = if hidden {
            0
        } else {
            add(edge[0], measured.baseline)?.min(row.rect.height)
        };
        let [natural_w, natural_h, natural_b] = precise.unwrap_or([
            points(measured.width),
            points(measured.height),
            points(measured.baseline),
        ]);
        #[cfg(exact_typography)]
        {
            row.content_baseline = natural_b.to_bits();
        }
        let outer = |grid, fixed: Option<i32>, natural, edges| {
            if hidden || fixed.is_some() {
                points(grid)
            } else {
                natural + points(edges)
            }
        };
        let w = outer(row.rect.width, width, natural_w, edges[0]);
        let h = outer(row.rect.height, height, natural_h, edges[1]);
        let b = if hidden {
            0.
        } else {
            (points(edge[0]) + natural_b).min(h)
        };
        let x = if row.parent.is_none() {
            if row.style.direction == Direction::Rtl && !hidden {
                row.rect.x = space
                    .width
                    .checked_sub(row.rect.width)
                    .ok_or(CoreFault::IntegerOverflow)?;
                points(space.width) - w
            } else {
                row.rect.x = 0;
                0.
            }
        } else {
            x
        };
        row.precise = PointFrame::pack([x, y, w, h, b], row.rect, row.baseline);
        row.natural = precise.map(|p| p[1].to_bits());
        row.available = available;
        row.dirty = false;
        row.participates = !hidden;
        row.caption = caption;
        Ok(row.outer())
    }
    fn flex_items(
        &mut self,
        first: Option<SlotId>,
        flow: &Flow,
        j: &mut TxnJournal,
        links: &LayoutLinks,
        depth: u16,
    ) -> Result<(Vec<(SlotId, Measurement)>, i32), CoreFault> {
        let offer = Available {
            space: flow.content,
            assigned: [None; 2],
            unwrapped: false,
            definite_height_basis: flow.definite_height,
            flex_item: flow.flex,
            fill_width: !flow.row && flow.align == Align::Stretch,
            fill_height: flow.row && flow.align == Align::Stretch && flow.definite_height,
        };
        let mut children = Vec::new();
        let mut child = first;
        let mut cross = 0;
        while let Some(id) = child {
            #[cfg(debug_assertions)]
            {
                self.counters.child_visits += 1;
            }
            if self.row(id)?.style.absolute {
                if links.placement.absolute.is_none() {
                    return Err(CoreFault::InvalidPlan);
                }
                child = self.row(id)?.next;
                continue;
            }
            let size = self.solve(id, offer, j, links, depth)?;
            let row = self.row(id)?;
            child = row.next;
            if !row.participates {
                continue;
            }
            cross = cross.max(size.height);
            children.try_reserve(1)?;
            children.push((id, size));
        }
        let line = if flow.definite_height {
            flow.content.height
        } else {
            cross
        };
        if flow.row && flow.align == Align::Stretch && !flow.definite_height {
            #[cfg(debug_assertions)]
            {
                self.counters.line_item_reads += children.len() as u64;
            }
            for (id, size) in &mut children {
                if matches!(
                    self.row(*id)?.style.height,
                    StyleValue::Auto | StyleValue::Percent(_)
                ) && size.height != line
                {
                    let mut offer = self.row(*id)?.available;
                    offer.assigned[1] = Some(line);
                    *size = self.solve(*id, offer, j, links, depth)?;
                }
            }
        }
        Ok((children, line))
    }

    fn flow(
        &mut self,
        first: Option<SlotId>,
        flow: Flow,
        j: &mut TxnJournal,
        links: &LayoutLinks,
        depth: u16,
    ) -> Result<(Measurement, Option<[f32; 3]>), CoreFault> {
        #[cfg(debug_assertions)]
        {
            self.counters.containers_laid_out += 1;
        }
        let mut cursor = 0;
        let mut cross = 0;
        let mut baseline = 0;
        let mut occupied = false;
        if let (Some(solver), Some(first)) = (links.solver, first) {
            let candidate = ContainerContext {
                seam: self,
                first,
                flow: &flow,
                journal: j,
                links,
                depth,
            };
            if let Some(size) = solver(candidate)? {
                return Ok(size);
            }
        }
        if let Some(parent) = first
            .map(|f| self.row(f))
            .transpose()?
            .and_then(|r| r.parent)
        {
            if self.row(parent)?.job {
                self.edit(parent, j)?.job = false;
            }
        }
        let (children, cross_extent) = self.flex_items(first, &flow, j, links, depth)?;
        #[cfg(debug_assertions)]
        {
            self.counters.line_item_reads += children.len() as u64;
        }
        // A width the surrounding layout does not give is the content's own: the line's
        // extent in a row, the widest item in a column.
        let inner = if flow.definite_width {
            flow.content.width
        } else if flow.row {
            children
                .iter()
                .try_fold(0, |w, (_, size)| add(w, size.width))?
                + flow.gap * (children.len() as i32 - 1).max(0)
        } else {
            children
                .iter()
                .map(|(_, size)| size.width)
                .max()
                .unwrap_or(0)
        };
        let precise = links.text.point_geometry();
        let mut point_flow = PointFlow::default();
        let point_extent = if precise && flow.row && !flow.definite_height {
            #[cfg(debug_assertions)]
            {
                self.counters.line_item_reads += children.len() as u64;
            }
            children.iter().try_fold(0f32, |h, (id, _)| {
                Ok::<_, CoreFault>(h.max(self.row(*id)?.points()[3]))
            })?
        } else if flow.row {
            points(cross_extent)
        } else {
            points(inner)
        };
        for (id, size) in children {
            let row = self.row(id)?;
            if occupied {
                cursor = add(cursor, flow.gap)?;
            }
            let (main_size, cross_size, cross_space) = if flow.row {
                (size.width, size.height, cross_extent)
            } else {
                (size.height, size.width, inner)
            };
            let free = cross_space
                .checked_sub(cross_size)
                .ok_or(CoreFault::IntegerOverflow)?;
            let offset = match flow.align {
                Align::Center => free / 2,
                Align::End | Align::FlexEnd => free,
                _ => 0,
            };
            let (x, y) = if flow.row {
                (cursor, offset)
            } else {
                (offset, cursor)
            };
            let x = if flow.rtl {
                inner
                    .checked_sub(add(x, size.width)?)
                    .ok_or(CoreFault::IntegerOverflow)?
            } else {
                x
            };
            let [dx, dy] = row.style.inset_shift(if flow.rtl {
                Direction::Rtl
            } else {
                Direction::Ltr
            });
            let (x, y) = (
                add(add(flow.edge[3], x)?, dx)?,
                add(add(flow.edge[0], y)?, dy)?,
            );
            let packed = if precise {
                let mut frame = row.points();
                point_flow.observe(row.precise.is_some());
                let pos = point_flow.place(frame, &flow, occupied, point_extent, inner);
                frame[..2].copy_from_slice(&[pos[0] + points(dx), pos[1] + points(dy)]);
                PointFrame::pack(frame, Rect { x, y, ..row.rect }, row.baseline)
            } else {
                None
            };
            if (row.rect.x, row.rect.y, row.precise) != (x, y, packed) {
                let r = self.edit(id, j)?;
                r.rect.x = x;
                r.rect.y = y;
                r.precise = packed;
            }
            if !occupied {
                baseline = add(y - flow.edge[0], size.baseline)?;
            }
            occupied = true;
            cursor = add(cursor, main_size)?;
            cross = cross.max(cross_size);
        }
        let (width, height) = if flow.row {
            (cursor, cross)
        } else {
            (cross, cursor)
        };
        Ok((
            Measurement {
                width,
                height,
                baseline,
            },
            point_flow.result(flow.row),
        ))
    }
}
fn border_edges(style: &ComputedStyle, basis: i32) -> Result<[i32; 4], CoreFault> {
    let uniform = dimension(style.border, basis)?;
    let mut edges = [0; 4];
    for (edge, paint) in edges.iter_mut().zip(style.painted_border()) {
        *edge = add(uniform, point_units(paint)?)?;
    }
    Ok(edges)
}
fn box_edges(style: &ComputedStyle, basis: i32) -> Result<[i32; 4], CoreFault> {
    let mut edges = border_edges(style, basis)?;
    for (edge, padding) in edges.iter_mut().zip(style.padding) {
        *edge = add(*edge, dimension(padding, basis)?)?;
    }
    Ok(edges)
}
fn dimension(v: StyleValue, basis: i32) -> Result<i32, CoreFault> {
    Ok(v.length(basis)?.unwrap_or(0).max(0))
}
struct Flow {
    overflow: [u16; 2],
    row: bool,
    align: Align,
    rtl: bool,
    gap: i32,
    edge: [i32; 4],
    content: Constraints,
    /// The surrounding layout gives the width; otherwise it is the content's fit.
    definite_width: bool,
    definite_height: bool,
    flex: bool,
    wrap: u16,
    cross_gap: i32,
    justify: u16,
    align_content: u16,
}

#[cfg(test)]
use crate as engine;
#[cfg(test)]
#[path = "../tests/layout_seam/seeds.rs"]
mod seeds;
#[cfg(test)]
mod tests {
    use super::*;
    use crate::CoreSession;

    #[cfg(debug_assertions)]
    #[test]
    fn boundary_observer_rejects_unconditional_parent_invalidation() {
        let c = seeds::edit_list(|t| {
            let s = &mut t.session;
            s.layout
                .flush_boundaries(&mut s.scratch.journal, &LayoutLinks::default(), |_, _| {
                    false
                })
        });
        assert!(!seeds::isolated(c));
        assert_eq!((c.containers_laid_out, c.child_visits), (1, 10_000));
    }

    #[test]
    fn refusal_observer_rejects_skipped_layout_replay() {
        for skip in [false, true] {
            let mut s = CoreSession::new(4);
            let (root, children) = seeds::list(&mut s, 4);
            let image = |s: &CoreSession| {
                core::iter::once(root)
                    .chain(children.iter().copied())
                    .map(|id| s.layout.row(id).unwrap().clone())
                    .collect::<Vec<_>>()
            };
            let before = image(&s);
            seeds::refuse(&mut s, children[1], |q| {
                if skip {
                    q.turn.session.scratch.journal.drop_layout_records();
                }
            });
            assert_eq!(image(&s) == before, !skip);
            let next = s.turn(|t| t.into_view(|q| q.layout(children[1]))).unwrap();
            assert_eq!(next == before[2].output(), !skip);
        }
    }
}

impl crate::CoreSession {
    /// Apply a viewport to every root in one layout turn.
    pub fn resize_roots(
        &mut self,
        roots: &[crate::SlotId],
        space: Constraints,
    ) -> Result<(), crate::CoreVerdict> {
        self.turn(|turn| {
            roots
                .iter()
                .try_for_each(|&id| turn.constrain_root(id, space))
        })
    }
}
