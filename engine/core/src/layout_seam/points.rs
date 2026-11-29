//! The host's text receipt in points. Grid geometry remains the solver input.
use super::*;
use alloc::rc::Rc;

/// What a point-space host measures: the text, its resolved style and the offered width,
/// infinite for an unwrapped measurement.
pub struct TextRequest<'a> {
    pub text: &'a str,
    pub size: f32,
    pub weight: u16,
    pub direction: Direction,
    /// One plus the format-6 text alignment, or zero for the initial value.
    pub alignment: u8,
    pub field: bool,
    pub leading: Option<f32>,
    pub width: f32,
    pub min_content: bool,
}
pub type MeasurePoints = Rc<dyn Fn(&TextRequest<'_>) -> [f32; 3]>;

pub(super) struct PlatformText(pub MeasurePoints);
impl TextMeasurer for PlatformText {
    fn min_content(&self, text: &str, size: FontSize) -> Result<Measurement, CoreFault> {
        self.read(text, size, 0., true).map(|m| m.0)
    }
    fn point_geometry(&self) -> bool {
        true
    }
    fn receipt(
        &self,
        text: &str,
        size: FontSize,
        width: i32,
    ) -> Result<(Measurement, Option<[f32; 3]>), CoreFault> {
        self.read(text, size, points(width), false)
    }
    fn unwrapped(
        &self,
        text: &str,
        size: FontSize,
        _: i32,
    ) -> Result<(Measurement, Option<[f32; 3]>), CoreFault> {
        self.read(text, size, f32::INFINITY, false)
    }
    fn field_receipt(
        &self,
        multiline: bool,
        size: FontSize,
        width: i32,
    ) -> Result<(Measurement, Option<[f32; 3]>), CoreFault> {
        self.unwrapped(FIELD_SAMPLES[usize::from(multiline)], size, width)
    }
}
impl PlatformText {
    fn read(
        &self,
        text: &str,
        size: FontSize,
        offer: f32,
        min_content: bool,
    ) -> Result<(Measurement, Option<[f32; 3]>), CoreFault> {
        let p = (self.0)(&TextRequest {
            text,
            size: size.points,
            weight: size.weight,
            direction: size.direction,
            alignment: size.alignment,
            field: size.field,
            leading: size.leading,
            width: offer,
            min_content,
        });
        if p[2] > p[1] {
            return Err(CoreFault::OutOfBounds);
        }
        Ok((
            Measurement {
                width: point_units(p[0])?,
                height: point_units(p[1])?,
                baseline: point_units(p[2])?,
            },
            Some(p),
        ))
    }
}

pub(super) fn points(n: i32) -> f32 {
    n as f32 / 64.
}

/// Point-space frame and first baseline. Only a fractional host receipt needs storage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PointFrame(pub(crate) [u32; 5]);
impl PointFrame {
    fn fixed(rect: Rect, baseline: i32) -> [f32; 5] {
        [rect.x, rect.y, rect.width, rect.height, baseline].map(points)
    }
    pub(super) fn unpack(precise: Option<Self>, rect: Rect, baseline: i32) -> [f32; 5] {
        precise.map_or_else(|| Self::fixed(rect, baseline), |v| v.0.map(f32::from_bits))
    }
    pub(super) fn pack(values: [f32; 5], rect: Rect, baseline: i32) -> Option<Self> {
        (values != Self::fixed(rect, baseline)).then(|| Self(values.map(f32::to_bits)))
    }
}
impl LayoutOutput {
    pub fn points(&self) -> [f32; 5] {
        PointFrame::unpack(self.precise, self.rect, self.baseline)
    }
}
impl LayoutRow {
    pub(super) fn points(&self) -> [f32; 5] {
        PointFrame::unpack(self.precise, self.rect, self.baseline)
    }
}

#[derive(Default)]
pub(super) struct PointFlow {
    cursor: f32,
    cross: f32,
    baseline: f32,
    active: bool,
    /// The items' main sizes summed alone, and how many: the current engine sizes an
    /// automatic column as that sum, then the gaps' total, in binary32, and places its
    /// items by the cursor.
    mains: f32,
    items: u32,
    gap: f32,
    /// The main offset the current engine places the next item from: the start edge,
    /// then each item's gap and size added as one term.
    offset: Option<f32>,
}
impl PointFlow {
    pub(super) fn place(
        &mut self,
        frame: [f32; 5],
        flow: &Flow,
        occupied: bool,
        extent: f32,
        inner: i32,
    ) -> [f32; 2] {
        let [_, _, w, h, baseline] = frame;
        let (main, cross) = if flow.row { (w, h) } else { (h, w) };
        let total = *self
            .offset
            .get_or_insert(points(flow.edge[if flow.row { 3 } else { 0 }]));
        let spacing = if occupied { points(flow.gap) } else { 0. };
        let at = total + spacing;
        self.offset = Some(total + (spacing + main));
        if occupied {
            self.cursor += points(flow.gap);
        }
        self.gap = points(flow.gap);
        self.mains += main;
        self.items += 1;
        let free = extent - cross;
        let offset = match flow.align {
            Align::Center => free / 2.,
            Align::End | Align::FlexEnd => free,
            _ => 0.,
        };
        let (mut x, y) = if flow.row {
            (self.cursor, offset)
        } else {
            (offset, self.cursor)
        };
        if flow.rtl {
            x = points(inner) - (x + w);
        }
        if !occupied {
            self.baseline = y + baseline;
        }
        self.cursor += main;
        self.cross = self.cross.max(cross);
        let mut origin = [x + points(flow.edge[3]), y + points(flow.edge[0])];
        if !(flow.row && flow.rtl) {
            origin[usize::from(!flow.row)] = at;
        }
        origin
    }
    pub(super) fn observe(&mut self, precise: bool) {
        self.active |= precise;
    }
    pub(super) fn result(self, row: bool) -> Option<[f32; 3]> {
        let (w, h) = if row {
            (self.cursor, self.cross)
        } else {
            let gaps = self.gap * self.items.saturating_sub(1) as f32;
            (self.cross, self.mains + gaps)
        };
        self.active.then_some([w, h, self.baseline])
    }
}

/// Hosts read local frames obtained from absolute point-space origins. Floating
/// addition along the parent path is observable when the parent origin is large.
impl crate::CoreSession {
    pub fn host_frame(&self, row: &crate::scene_delta::TextNode) -> [f32; 4] {
        let [x, y, w, h] = row.frame();
        let mut parent = row.layout.and_then(|l| l.parent);
        let mut path = Vec::new();
        while let Some(p) = parent.and_then(|id| self.layout.rows.get(id)) {
            let [px, py, ..] = p.points();
            path.push((px, py));
            parent = p.parent;
        }
        let (px, py) = path
            .into_iter()
            .rev()
            .fold((0., 0.), |(x, y), (dx, dy)| (x + dx, y + dy));
        [(px + x) - px, (py + y) - py, w, h]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An automatic column is its items' sum, then the gaps' total, as the current engine
    /// sizes it in binary32; the cursor that places the items interleaves the gaps and
    /// rounds differently on these heights.
    #[test]
    fn a_column_is_its_items_sum_then_its_gaps() {
        // Text heights at 1.2 times sizes from 9 to 24 points: the first three whose two
        // orders round apart.
        let sizes =
            (9..25).flat_map(|a| (9..25).flat_map(move |b| (9..25).map(move |c| [a, b, c])));
        let heights = sizes
            .map(|s| s.map(|n| n as f32 * 1.2))
            .find(|h| ((h[0] + 13.) + h[1] + 13.) + h[2] != h.iter().sum::<f32>() + 26.)
            .expect("two orders that round apart");
        let taffy = heights.iter().sum::<f32>() + 13. * 2.;
        let flow = Flow {
            overflow: [0; 2],
            row: false,
            align: Align::Stretch,
            rtl: false,
            gap: 13 * 64,
            edge: [0; 4],
            content: Constraints::new(320 * 64, 640 * 64),
            definite_width: true,
            definite_height: false,
            flex: true,
            wrap: 0,
            cross_gap: 0,
            justify: 0,
            align_content: 0,
        };
        let mut points = PointFlow::default();
        for (i, h) in heights.into_iter().enumerate() {
            points.observe(true);
            points.place([0., 0., 100., h, h * 0.8], &flow, i > 0, 320., 320 * 64);
        }
        assert_eq!(points.result(false).unwrap()[1], taffy);
    }
}
