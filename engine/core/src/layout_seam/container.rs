//! One formatting context laid out by a selected job. A job's receipts are installed
//! through the turn's journal, so a refused turn removes them with everything else.
use super::*;

pub struct Container {
    pub overflow: [u16; 2],
    pub space: Constraints,
    /// Otherwise the job sizes the root to its content within `space.width`.
    pub width_is_definite: bool,
    pub height_is_definite: bool,
    pub flex: bool,
    pub wrap: u16,
    pub row: bool,
    pub rtl: bool,
    pub align: Align,
    pub gap: [i32; 2],
    pub justify: u16,
    pub align_content: u16,
}
pub struct LeafSource {
    pub minimum: Measurement,
    pub natural: Measurement,
    pub at_width: alloc::boxed::Box<dyn Fn(i32) -> Result<Measurement, CoreFault>>,
}
pub struct ContainerItem {
    pub leaf: Option<alloc::rc::Rc<LeafSource>>,
    pub child: Option<alloc::boxed::Box<ContainerItem>>,
    pub node: SlotId,
    pub size: [StyleValue; 2],
    pub limits: [[StyleValue; 2]; 2],
    pub padding: [StyleValue; 4],
    pub border: [i32; 4],
    pub border_box: bool,
    pub align_self: u16,
    pub overflow: [u16; 2],
    pub shrink: f32,
}
pub(super) struct ChildPlacement {
    pub(super) node: SlotId,
    pub(super) rect: Rect,
    pub(super) install: fn(
        &mut LayoutSeam,
        SlotId,
        Rect,
        &Flow,
        &mut TxnJournal,
        &LayoutLinks,
        u16,
    ) -> Result<(Measurement, Option<[f32; 3]>), CoreFault>,
}
pub struct PlacedItem {
    pub node: SlotId,
    pub rect: Rect,
    pub child: Option<(SlotId, Rect)>,
}
pub struct ContainerReceipt {
    /// Reachable bounds relative to the content job's scrollport.
    pub scroll: Option<Rect>,
    /// The root's used content width where it was not definite.
    pub width: Option<i32>,
    pub frames: Vec<PlacedItem>,
    #[cfg(debug_assertions)]
    pub work: u64,
    #[cfg(debug_assertions)]
    pub questions: u64,
}
pub type ContainerJob = fn(&Container, &[ContainerItem]) -> Result<ContainerReceipt, CoreFault>;
pub type ContainerResult = Result<Option<(Measurement, Option<[f32; 3]>)>, CoreFault>;
pub type ContainerSolver = fn(ContainerContext<'_>) -> ContainerResult;

/// A selected link can ask for this formatting context's typed items and install
/// its keyed receipts. The journal and layout storage stay with the session.
pub struct ContainerContext<'a> {
    pub(super) seam: &'a mut LayoutSeam,
    pub(super) first: SlotId,
    pub(super) flow: &'a Flow,
    pub(super) journal: &'a mut TxnJournal,
    pub(super) links: &'a LayoutLinks,
    pub(super) depth: u16,
}
impl ContainerContext<'_> {
    pub fn run(self, job: ContainerJob) -> ContainerResult {
        self.seam.solve_container(
            self.first,
            self.flow,
            self.journal,
            self.links,
            self.depth,
            job,
        )
    }
}

impl LayoutSeam {
    /// Install the accepted block child's placement in the same journal as its parent.
    pub(super) fn placed_child(
        &mut self,
        id: SlotId,
        rect: Rect,
        flow: &Flow,
        j: &mut TxnJournal,
        links: &LayoutLinks,
        depth: u16,
    ) -> Result<(Measurement, Option<[f32; 3]>), CoreFault> {
        let size = self.solve(
            id,
            Available {
                space: flow.content,
                assigned: [Some(rect.width), Some(rect.height)],
                definite_height_basis: flow.definite_height,
                flex_item: false,
                fill_width: true,
                fill_height: false,
            },
            j,
            links,
            depth,
        )?;
        let row = self.row(id)?;
        let placed = Rect {
            x: rect.x,
            y: rect.y,
            ..row.rect
        };
        let mut points_frame = row.points();
        points_frame[0] = points(rect.x);
        points_frame[1] = points(rect.y);
        let natural = row
            .natural
            .map(f32::from_bits)
            .filter(|&n| point_units(n) == Ok(rect.height))
            .unwrap_or(points(rect.height));
        points_frame[3] = natural;
        let packed = PointFrame::pack(points_frame, placed, row.baseline);
        if placed != row.rect || packed != row.precise {
            let row = self.edit(id, j)?;
            row.rect = placed;
            row.precise = packed;
        }
        let x = rect
            .x
            .checked_sub(flow.edge[3])
            .ok_or(CoreFault::IntegerOverflow)?;
        let y = rect
            .y
            .checked_sub(flow.edge[0])
            .ok_or(CoreFault::IntegerOverflow)?;
        let content = Measurement {
            width: add(x, rect.width)?,
            height: add(y, rect.height)?,
            baseline: add(y, size.baseline)?,
        };
        let precise = (natural != points(rect.height)).then_some([
            points(content.width),
            points(y) + natural,
            points(content.baseline),
        ]);
        Ok((content, precise))
    }
    fn container_item(
        &self,
        id: SlotId,
        flow: &Flow,
        links: &LayoutLinks,
    ) -> Result<ContainerItem, CoreFault> {
        let row = self.row(id)?;
        let style = &row.style;
        Ok(ContainerItem {
            child: None,
            leaf: if row.kind == LayoutKind::Button {
                let [width, height] = named::BUTTON_SIZE;
                let m = Measurement {
                    width,
                    height,
                    baseline: height,
                };
                Some(alloc::rc::Rc::new(LeafSource {
                    natural: m,
                    minimum: m,
                    at_width: alloc::boxed::Box::new(move |_| Ok(m)),
                }))
            } else if row.kind.is_text() && row.kind != LayoutKind::AbsentText {
                let measure = links.text.clone();
                let font = row.font();
                let field = matches!(row.kind, LayoutKind::Field | LayoutKind::TextArea);
                let multiline = row.kind == LayoutKind::TextArea;
                let sample = if field {
                    alloc::string::String::new()
                } else {
                    row.text.try_string()?
                };
                // A field is sized by the call the retained path makes.
                let natural = if field {
                    measure
                        .field_receipt(multiline, font, flow.content.width)?
                        .0
                } else {
                    measure.unwrapped(&sample, font, flow.content.width)?.0
                };
                let minimum = if field {
                    natural
                } else {
                    measure.min_content(&sample, font)?
                };
                #[cfg(debug_assertions)]
                let asked = {
                    self.asked.set(self.asked.get() + 1 + u64::from(!field));
                    self.asked.clone()
                };
                // A job can ask one width more than once; the host answers it once.
                let last = core::cell::Cell::new(None);
                Some(alloc::rc::Rc::new(LeafSource {
                    natural,
                    minimum,
                    at_width: alloc::boxed::Box::new(move |width| {
                        if field {
                            return Ok(natural);
                        }
                        if let Some((_, m)) = last.get().filter(|(w, _)| *w == width) {
                            return Ok(m);
                        }
                        #[cfg(debug_assertions)]
                        asked.set(asked.get() + 1);
                        let m = measure.receipt(&sample, font, width)?.0;
                        last.set(Some((width, m)));
                        Ok(m)
                    }),
                }))
            } else {
                None
            },
            node: id,
            limits: style.limits,
            size: [style.width, style.height],
            padding: style.padding,
            border: border_edges(style, flow.content.width)?,
            border_box: style.border_box,
            align_self: style.align_self,
            overflow: row.overflow(),
            shrink: style.shrink(),
        })
    }
    pub(super) fn solve_container(
        &mut self,
        first: SlotId,
        flow: &Flow,
        j: &mut TxnJournal,
        links: &LayoutLinks,
        depth: u16,
        solver: ContainerJob,
    ) -> ContainerResult {
        let mut items = Vec::new();
        let mut child = Some(first);
        while let Some(id) = child {
            let row = self.row(id)?;
            let button = row.kind == LayoutKind::Button;
            fn item(r: &LayoutRow) -> super::eligibility::Item<'_> {
                super::eligibility::Item {
                    style: &r.style,
                    text: r.kind.is_text(),
                    button: r.kind == LayoutKind::Button,
                    plain_text: r.kind == LayoutKind::Text,
                }
            }
            let only = row.first.filter(|&inner| row.last == Some(inner));
            let content = only
                .map(|inner| self.row(inner))
                .transpose()?
                .filter(|c| c.first.is_none());
            if !super::eligibility::job_item(
                flow.row,
                !flow.flex,
                first == id && row.next.is_none(),
                item(row),
                row.first.is_some(),
                content.map(item),
            ) {
                return Ok(None);
            }
            let mut item = self.container_item(id, flow, links)?;
            if let Some(inner) = only.filter(|_| !button) {
                item.child = Some(alloc::boxed::Box::new(
                    self.container_item(inner, flow, links)?,
                ));
            }
            items.try_reserve(1)?;
            items.push(item);
            child = row.next;
            #[cfg(debug_assertions)]
            {
                self.counters.child_visits +=
                    1 + u64::from(items.last().is_some_and(|item| item.child.is_some()));
            }
        }
        let container = Container {
            overflow: flow.overflow,
            space: flow.content,
            width_is_definite: flow.definite_width,
            height_is_definite: flow.definite_height,
            flex: flow.flex,
            wrap: flow.wrap,
            row: flow.row,
            rtl: flow.rtl,
            align: flow.align,
            gap: if flow.row {
                [flow.cross_gap, flow.gap]
            } else {
                [flow.gap, flow.cross_gap]
            },
            justify: flow.justify,
            align_content: flow.align_content,
        };
        let receipts = solver(&container, &items)?;
        if let Some(parent) = self.row(first)?.parent {
            if !self.row(parent)?.job {
                self.edit(parent, j)?.job = true;
            }
        }
        #[cfg(debug_assertions)]
        {
            self.counters.solver_work += receipts.work;
            self.counters.solver_questions += receipts.questions;
            self.counters.host_measurements += self.asked.replace(0);
        }
        if receipts.scroll.is_some() != container.overflow.iter().any(|axis| matches!(axis, 1..=3))
            || receipts.frames.len() != items.len()
            || receipts.width.is_some() == container.width_is_definite
        {
            return Err(CoreFault::MalformedRecord);
        }
        let mut content = Measurement::default();
        let mut natural_height = 0f32;
        let mut stretched = Vec::new();
        // The tallest item that kept its own height, in the host's points.
        let mut line = 0f32;
        for (index, (placed, item)) in receipts.frames.into_iter().zip(items).enumerate() {
            let PlacedItem {
                node: id,
                rect,
                child,
            } = placed;
            if child.map(|c| c.0) != item.child.as_ref().map(|c| c.node) {
                return Err(CoreFault::StaleSlot);
            }
            if rect.width < 0
                || rect.height < 0
                || child.is_some_and(|(_, r)| r.width < 0 || r.height < 0)
            {
                return Err(CoreFault::OutOfBounds);
            }
            if id != item.node {
                return Err(CoreFault::StaleSlot);
            }
            let offer = Available {
                space: flow.content,
                assigned: [Some(rect.width), Some(rect.height)],
                definite_height_basis: flow.definite_height,
                flex_item: flow.flex,
                fill_width: false,
                fill_height: false,
            };
            let nested = child.map(|(node, rect)| ChildPlacement {
                node,
                rect,
                install: LayoutSeam::placed_child,
            });
            let size = self.solve_placed(id, offer, j, links, depth, nested)?;
            let row = self.row(id)?;
            let [dx, dy] = row.style.inset_shift(if flow.rtl {
                Direction::Rtl
            } else {
                Direction::Ltr
            });
            let (x, y) = (
                add(add(rect.x, flow.edge[3])?, dx)?,
                add(add(rect.y, flow.edge[0])?, dy)?,
            );
            let mut frame = row.points();
            let mut own = !matches!(item.size[1], StyleValue::Auto | StyleValue::Percent(_));
            if !own {
                if let Some(h) = row.natural.map(f32::from_bits) {
                    let edges = box_edges(&row.style, flow.content.width)?;
                    let outer = h + points(add(edges[0], edges[2])?);
                    if point_units(outer)? == rect.height {
                        frame[3] = outer;
                        own = true;
                    }
                }
            }
            if own {
                line = line.max(frame[3]);
            }
            if flow.row && !flow.definite_height && flow.wrap == 0 && rect.y == 0 {
                stretched.try_reserve(1)?;
                stretched.push((id, rect.height));
            }
            natural_height = natural_height.max(points(rect.y) + frame[3]);
            frame[..2].copy_from_slice(&[points(x), points(y)]);
            let precise = PointFrame::pack(frame, Rect { x, y, ..row.rect }, row.baseline);
            if row.rect.x != x || row.rect.y != y || row.precise != precise {
                let row = self.edit(id, j)?;
                row.precise = precise;
                row.rect.x = x;
                row.rect.y = y;
            }
            content.width = content.width.max(add(rect.x, rect.width)?);
            content.height = content.height.max(add(rect.y, rect.height)?);
            if index == 0 {
                content.baseline = add(rect.y, size.baseline)?;
            }
            #[cfg(debug_assertions)]
            {
                self.counters.line_item_reads += 1;
            }
        }
        // An automatic line is as tall as its tallest item in the host's points, and an
        // item stretched to it takes that height.
        if point_units(line) == Ok(content.height) {
            for (id, height) in stretched {
                let row = self.row(id)?;
                let mut frame = row.points();
                if height == content.height && frame[3] != line {
                    frame[3] = line;
                    let precise = PointFrame::pack(frame, row.rect, row.baseline);
                    self.edit(id, j)?.precise = precise;
                }
            }
            natural_height = line;
        }
        if let Some(width) = receipts.width {
            content.width = width;
        }
        if let Some(scroll) = receipts.scroll {
            if scroll.width < 0 || scroll.height < 0 {
                return Err(CoreFault::MalformedRecord);
            }
            let bottom = add(scroll.y, scroll.height)?;
            // The scrollport includes its own space even when the children are shorter.
            // Only reachable overflow beyond it changes the retained content extent.
            if bottom > flow.content.height && bottom > content.height {
                content.height = bottom;
                natural_height = points(bottom);
            }
        }
        let precise = (natural_height != points(content.height)).then(|| {
            [
                points(content.width),
                natural_height,
                points(content.baseline),
            ]
        });
        Ok(Some((content, precise)))
    }
}
